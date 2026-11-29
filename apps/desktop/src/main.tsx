import React, { useEffect, useMemo, useState } from 'react';
import { createRoot } from 'react-dom/client';
import './style.css';
import type {
  AppConfig,
  Diagnostics,
  SensorCategory,
  SensorReading,
  SensorStatus,
  Snapshot,
} from './types';
import { getConfig, getDiagnostics, getSnapshot, isTauri, onSnapshot } from './api';
import { CoolingPanel, DevicesPanel, LightingPanel, ProfilesPanel, SensorsPanel } from './panels';

const CATEGORY_ORDER: SensorCategory[] = [
  'temperature',
  'utilization',
  'frequency',
  'power',
  'fan_speed',
  'voltage',
  'memory',
  'storage_health',
];

const CATEGORY_LABEL: Record<SensorCategory, string> = {
  temperature: 'Temperatures',
  utilization: 'Utilization',
  frequency: 'Clocks',
  power: 'Power',
  fan_speed: 'Fans',
  voltage: 'Voltages',
  memory: 'Memory',
  storage_health: 'Storage',
};

const STATUS_LABEL: Record<SensorStatus, string> = {
  available: 'live',
  stale: 'stale',
  unavailable: 'unavailable',
  unsupported: 'unsupported',
  permission_denied: 'no permission',
  error: 'error',
};

type Tab = 'monitoring' | 'sensors' | 'devices' | 'cooling' | 'lighting' | 'profiles';
const TABS: { id: Tab; label: string }[] = [
  { id: 'monitoring', label: 'Monitoring' },
  { id: 'sensors', label: 'Sensors' },
  { id: 'devices', label: 'Devices' },
  { id: 'cooling', label: 'Cooling' },
  { id: 'lighting', label: 'Lighting' },
  { id: 'profiles', label: 'Profiles' },
];

function formatValue(reading: SensorReading): string {
  if (reading.value === null) return '—';
  if (reading.status !== 'available' && reading.status !== 'stale') return '—';
  const v = reading.value;
  switch (reading.unit) {
    case 'bytes':
      return `${(v / 1e9).toFixed(1)} GB`;
    case '%':
      return `${v.toFixed(0)}%`;
    case 'MHz':
      return v >= 1000 ? `${(v / 1000).toFixed(2)} GHz` : `${v.toFixed(0)} MHz`;
    case 'C':
      return `${v.toFixed(1)} °C`;
    case 'W':
      return `${v.toFixed(1)} W`;
    case 'V':
      return `${v.toFixed(3)} V`;
    case 'RPM':
      return `${v.toFixed(0)} RPM`;
    default:
      return reading.unit ? `${v} ${reading.unit}` : `${v}`;
  }
}

function Chip({ status }: { status: SensorStatus }) {
  return <span className={`chip chip-${status}`}>{STATUS_LABEL[status]}</span>;
}

function ReadingCard({ reading }: { reading: SensorReading }) {
  const usable = reading.status === 'available' || reading.status === 'stale';
  return (
    <article className={usable ? '' : 'card-nodata'}>
      <div className="card-head">
        <p className="muted">{reading.name.toUpperCase()}</p>
        <Chip status={reading.status} />
      </div>
      <h2>{formatValue(reading)}</h2>
      <small>
        {reading.source}
        {reading.quality_note ? ` · ${reading.quality_note}` : ''}
      </small>
    </article>
  );
}

function usable(r: SensorReading | null | undefined): r is SensorReading {
  return !!r && (r.status === 'available' || r.status === 'stale') && r.value !== null;
}

function Gauge({
  frac,
  accent,
  valueText,
  subText,
  size = 128,
}: {
  frac: number;
  accent: string;
  valueText: string;
  subText: string;
  size?: number;
}) {
  const stroke = 11;
  const cx = size / 2;
  const r = cx - stroke;
  const c = 2 * Math.PI * r;
  const f = Math.max(0, Math.min(1, Number.isFinite(frac) ? frac : 0));
  return (
    <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} className="gauge">
      <circle cx={cx} cy={cx} r={r} fill="none" stroke="#2a3340" strokeWidth={stroke} />
      <circle
        cx={cx}
        cy={cx}
        r={r}
        fill="none"
        stroke={accent}
        strokeWidth={stroke}
        strokeLinecap="round"
        strokeDasharray={`${f * c} ${c}`}
        transform={`rotate(-90 ${cx} ${cx})`}
      />
      <text x={cx} y={cx} textAnchor="middle" dominantBaseline="middle" className="gauge-value">
        {valueText}
      </text>
      <text x={cx} y={cx + 20} textAnchor="middle" className="gauge-sub">
        {subText}
      </text>
    </svg>
  );
}

function StatRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="stat">
      <span className="stat-label">{label}</span>
      <span className="stat-val">{value}</span>
    </div>
  );
}

function clockStr(r: SensorReading | null): string {
  if (!usable(r)) return 'n/a';
  const v = r.value as number;
  return v >= 1000 ? `${(v / 1000).toFixed(2)} GHz` : `${v.toFixed(0)} MHz`;
}
function tempStr(r: SensorReading | null): string {
  return usable(r) ? `${(r.value as number).toFixed(1)} °C` : 'n/a';
}

function MonitoringView({ snapshot, error }: { snapshot: Snapshot | null; error: string | null }) {
  const rs = snapshot?.readings ?? [];
  const byId = (id: string) => rs.find((x) => x.id === id) ?? null;
  const temps = rs.filter((x) => x.category === 'temperature');
  const fans = rs.filter((x) => x.category === 'fan_speed');

  // Filter temperatures: exclude CPU/GPU core temps, show only supplementary component temps
  const supplementaryTemps = temps.filter((t) => {
    const name = (t.name + t.id).toLowerCase();
    // Exclude CPU and GPU core/main temperatures
    if (/^cpu|^gpu|core|hotspot|edge|amdgpu|tctl|k10|package/.test(name)) {
      return false;
    }
    // Include supplementary component temperatures
    if (/nvme|ssd|sata|drive|storage|ram|dimm|memory|motherboard|vrm|vcore/.test(name)) {
      return true;
    }
    return false;
  });

  // Get actual hardware names (derive from sensor data or use defaults)
  const getCpuName = (): string => {
    // Look for CPU identification in device_id or name fields
    for (const r of rs) {
      const id = (r.device_id || '').toLowerCase();
      const name = (r.name || '').toLowerCase();

      // Match patterns like "cpu__0__amd_ryzen" or similar
      if (id.includes('amd_ryzen') || id.includes('ryzen')) {
        const match = id.match(/amd_ryzen[_\s]*(\d+)[_\s]*(\d+)([a-z])?/i);
        if (match) {
          const series = match[1];
          const model = match[2];
          const suffix = match[3] || 'g';
          return `AMD Ryzen ${series} ${model}${suffix.toUpperCase()}`;
        }
      }

      // Check if name field has CPU model info
      if (name.includes('ryzen') || name.includes('amd')) {
        return r.name;
      }
    }
    return 'CPU';
  };

  const getGpuName = (): string => {
    // Look for GPU model identification
    for (const r of rs) {
      const id = (r.device_id || '').toLowerCase();
      const name = (r.name || '').toLowerCase();

      // Match RX 9070, RX 7900, etc.
      if (id.includes('rx_9070') || id.includes('radeon_rx_9070')) {
        return 'AMD Radeon RX 9070';
      }
      if (id.includes('radeon_rx') || id.includes('rx')) {
        const match = id.match(/(?:radeon_)?rx[_\s]*(\d+)(?:xt)?/i);
        if (match) {
          return `AMD Radeon RX ${match[1]}`;
        }
      }

      // Check name field
      if (name.includes('radeon')) {
        return r.name;
      }
    }
    return 'GPU';
  };

  // Identify physical drives and map their temperature sensors
  const identifyPhysicalDrives = () => {
    const drives: Record<string, { name: string; temps: SensorReading[] }> = {};

    for (const temp of temps) {
      const id = (temp.id || '').toLowerCase();
      const name = (temp.name || '').toLowerCase();
      const deviceId = (temp.device_id || '').toLowerCase();

      // Identify specific SSDs by model
      if (name.includes('crucial') && name.includes('p5')) {
        const key = 'crucial_p5_1tb';
        if (!drives[key]) {
          drives[key] = { name: 'Crucial P5 Plus 1TB', temps: [] };
        }
        drives[key].temps.push(temp);
      } else if (name.includes('crucial') && name.includes('p3')) {
        const key = 'crucial_p3_1tb';
        if (!drives[key]) {
          drives[key] = { name: 'Crucial P3 1TB', temps: [] };
        }
        drives[key].temps.push(temp);
      }
    }

    return drives;
  };

  const drivesMap = identifyPhysicalDrives();

  const cpuUsage = byId('cpu.utilization.total');
  const cpuClock = byId('cpu.frequency.core');
  const cpuCores = byId('cpu.cores');
  const cpuTemp =
    temps.find((t) => usable(t) && /cpu|tctl|k10|package|core/i.test(t.name + t.id)) ?? null;

  const gpuUsage = byId('gpu.utilization.core') ?? byId('gpu.utilization.total');
  const gpuClock = byId('gpu.frequency.core');
  const gpuTemp =
    temps.find((t) => usable(t) && /gpu|hotspot|edge|amdgpu/i.test(t.name + t.id)) ?? null;

  const memUsed = byId('mem.used');
  const memTotal = byId('mem.total');
  const memAvail = byId('mem.available');

  const cpuPct = usable(cpuUsage) ? (cpuUsage.value as number) : null;
  const gpuPct = usable(gpuUsage) ? (gpuUsage.value as number) : null;
  const memUsedGb = usable(memUsed) ? (memUsed.value as number) / 1e9 : null;
  const memTotalGb = usable(memTotal) ? (memTotal.value as number) / 1e9 : null;
  const memFrac = memUsedGb !== null && memTotalGb ? memUsedGb / memTotalGb : 0;

  if (error) {
    return (
      <section className="notice">
        <strong>Telemetry unavailable.</strong>
        <br />
        {error}
      </section>
    );
  }
  if (rs.length === 0) {
    return <section className="notice">Awaiting first telemetry snapshot…</section>;
  }

  return (
    <>
      <div className="panels">
        <article className="panel">
          <div className="panel-head">
            <span className="panel-title">{getCpuName().toUpperCase()}</span>
          </div>
          <div className="panel-body">
            <Gauge
              frac={(cpuPct ?? 0) / 100}
              accent="#6fd3a0"
              valueText={cpuPct !== null ? `${cpuPct.toFixed(0)}%` : 'n/a'}
              subText="USAGE"
            />
            <div className="stats">
              <StatRow label="Temp" value={tempStr(cpuTemp)} />
              <StatRow label="Clock" value={clockStr(cpuClock)} />
              <StatRow label="Cores" value={usable(cpuCores) ? `${cpuCores.value}` : 'n/a'} />
            </div>
          </div>
        </article>

        <article className="panel">
          <div className="panel-head">
            <span className="panel-title">{getGpuName().toUpperCase()}</span>
          </div>
          <div className="panel-body">
            <Gauge
              frac={(gpuPct ?? 0) / 100}
              accent="#8c78ff"
              valueText={gpuPct !== null ? `${gpuPct.toFixed(0)}%` : 'n/a'}
              subText="USAGE"
            />
            <div className="stats">
              <StatRow label="Temp" value={tempStr(gpuTemp)} />
              <StatRow label="Clock" value={clockStr(gpuClock)} />
              {gpuPct === null && <small className="muted">Not exposed on this platform yet.</small>}
            </div>
          </div>
        </article>

        <article className="panel">
          <div className="panel-head">
            <span className="panel-title">MEMORY</span>
            <small className="muted">{memUsed?.source ?? ''}</small>
          </div>
          <div className="panel-body">
            <Gauge
              frac={memFrac}
              accent="#e8b64b"
              valueText={memUsedGb !== null ? `${memUsedGb.toFixed(1)}` : 'n/a'}
              subText="GB USED"
            />
            <div className="stats">
              <StatRow label="Total" value={memTotalGb !== null ? `${memTotalGb.toFixed(1)} GB` : 'n/a'} />
              <StatRow
                label="Available"
                value={usable(memAvail) ? `${((memAvail.value as number) / 1e9).toFixed(1)} GB` : 'n/a'}
              />
              <StatRow
                label="In use"
                value={memFrac ? `${(memFrac * 100).toFixed(0)}%` : 'n/a'}
              />
            </div>
          </div>
        </article>
      </div>

      <div className="panels">
        <article className="panel">
          <div className="panel-head">
            <span className="panel-title">TEMPERATURES</span>
          </div>
          <div className="tele-list">
            {supplementaryTemps.length === 0 && (
              <small className="muted">No component temperature sensors available. CPU and GPU temperatures are shown above.</small>
            )}
            {/* Show motherboard temperature if available */}
            {(() => {
              const mbTemp = supplementaryTemps.find((t) => /motherboard/.test(t.name + t.id)) ||
                supplementaryTemps.find((t) => /vrm|vcore/.test(t.name + t.id));
              return mbTemp ? (
                <div className="stat">
                  <span className="stat-label">Motherboard</span>
                  <span className="stat-val">{formatValue(mbTemp)}</span>
                </div>
              ) : null;
            })()}
            {/* Show identified physical drives */}
            {Object.entries(drivesMap).map(([key, drive]) => {
              const maxTemp = drive.temps.reduce<SensorReading | null>((max, t) => {
                if (!usable(t)) return max;
                if (!max || (t.value as number) > (max.value as number)) return t;
                return max;
              }, null);

              return (
                <div key={key} className="stat">
                  <span className="stat-label">{drive.name}</span>
                  <span className="stat-val">
                    {maxTemp ? formatValue(maxTemp) : '—'}
                  </span>
                </div>
              );
            })}
          </div>
        </article>

        <article className="panel">
          <div className="panel-head">
            <span className="panel-title">FANS</span>
          </div>
          <div className="tele-list">
            {fans.length === 0 && (
              <small className="muted">No fan tachometers exposed on this platform.</small>
            )}
            {fans.map((fn) => {
              // Improve fan labeling with friendly names
              const getFanLabel = (fanName: string): string => {
                const name = fanName.toLowerCase();
                if (name.includes('cpu_fan') || name.includes('cpu fan')) return 'CPU Fan';
                if (name.includes('cpu_opt') || name.includes('cpu opt')) return 'CPU OPT';
                if (name.includes('chassis_fan_1') || name.includes('chassis fan 1')) return 'Chassis Fan 1';
                if (name.includes('chassis_fan_2') || name.includes('chassis fan 2')) return 'Chassis Fan 2';
                if (name.includes('gpu_fan') || name.includes('gpu fan')) return 'GPU Fan';
                if (name.includes('pump')) return 'Pump';
                return fanName;
              };

              const label = getFanLabel(fn.name);
              const rpmValue = usable(fn) ? (fn.value as number) : 0;
              const isStopped = rpmValue === 0;

              return (
                <div key={fn.id} className="stat">
                  <span className="stat-label">{label}</span>
                  <span className="stat-val">
                    {formatValue(fn)}
                    {isStopped && usable(fn) && <small className="muted"> · Fan stopped</small>}
                  </span>
                </div>
              );
            })}
          </div>
        </article>
      </div>
    </>
  );
}

function App() {
  const [tab, setTab] = useState<Tab>('monitoring');
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [diag, setDiag] = useState<Diagnostics | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!isTauri) {
      setError('Not running inside the Tauri shell — start the app with `npm run tauri dev`.');
      return;
    }
    let unlisten: (() => void) | undefined;
    (async () => {
      try {
        setConfig(await getConfig());
        setSnapshot(await getSnapshot());
        setDiag(await getDiagnostics());
        unlisten = await onSnapshot((snap) => {
          setSnapshot(snap);
          getDiagnostics().then(setDiag).catch(() => {});
        });
      } catch (e) {
        setError(String(e));
      }
    })();
    return () => unlisten?.();
  }, []);

  const okProviders = diag?.providers.filter((p) => p.ok).length ?? 0;

  return (
    <main>
      <header>
        <div>
          <p className="eyebrow">HARDWARE CONTROL CENTRE</p>
          <h1>Shookshmam PC</h1>
          <p className="muted">Phases 1–5 · monitoring + gated control</p>
        </div>
        {config?.read_only === false && <span className="pill">CONTROL</span>}
      </header>

      <nav className="tabs">
        {TABS.map((t) => (
          <button
            key={t.id}
            className={`tab ${tab === t.id ? 'tab-active' : ''}`}
            onClick={() => setTab(t.id)}
          >
            {t.label}
          </button>
        ))}
      </nav>

      {config?.simulated && (
        <section className="notice notice-warn">
          <strong>Simulated data.</strong> No validated hardware provider is active, so monitoring
          values come from the built-in simulation (<code>source: simulation</code>). They are not
          real sensor readings.
        </section>
      )}

      {tab === 'monitoring' && <MonitoringView snapshot={snapshot} error={error} />}
      {tab === 'sensors' && <SensorsPanel />}
      {tab === 'devices' && <DevicesPanel />}
      {tab === 'cooling' && <CoolingPanel />}
      {tab === 'lighting' && <LightingPanel />}
      {tab === 'profiles' && <ProfilesPanel />}

      <footer>
        {okProviders} active provider{okProviders === 1 ? '' : 's'} ·{' '}
        {config ? `${config.sample_interval_ms} ms sampling` : 'sampling…'} ·{' '}
        {config ? `${config.history_retention_days}-day history` : 'history'} · Local only
        {snapshot ? ` · updated ${new Date(snapshot.timestamp_unix_ms).toLocaleTimeString()}` : ''}
      </footer>
    </main>
  );
}

createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
