import React, { useEffect, useMemo, useState } from 'react';
import type {
  ApplyPlan,
  ChannelInfo,
  Effect,
  FanCurve,
  LightingZone,
  Profile,
  Rgb,
  SensorReading,
  Snapshot,
  SensorCategory,
} from './types';
import {
  getFanChannels,
  getFanCurves,
  getLightingZones,
  getSupportBundle,
  isTauri,
  listProfiles,
  previewEffect,
  previewProfile,
  getSnapshot,
} from './api';

function GatedNotice({ children }: { children: React.ReactNode }) {
  return (
    <section className="notice notice-warn">
      <strong>Read-only.</strong> {children}
    </section>
  );
}

function useAsync<T>(load: () => Promise<T>, deps: React.DependencyList): [T | null, string | null] {
  const [value, setValue] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (!isTauri) {
      setError('Not running inside the Tauri shell.');
      return;
    }
    let active = true;
    load()
      .then((v) => active && setValue(v))
      .catch((e) => active && setError(String(e)));
    return () => {
      active = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
  return [value, error];
}

// --- Cooling ---

function CurveSvg({ curve }: { curve: FanCurve }) {
  const w = 160;
  const h = 72;
  const tMin = 20;
  const tMax = 100;
  const pts = curve.points
    .map((p) => {
      const x = ((p.temperature_c - tMin) / (tMax - tMin)) * w;
      const y = h - (p.duty_percent / 100) * h;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(' ');
  return (
    <svg width={w} height={h} className="curve-svg" role="img" aria-label={`${curve.name} curve`}>
      <polyline points={pts} fill="none" stroke="#6fd3a0" strokeWidth="2" />
    </svg>
  );
}

export function CoolingPanel() {
  const [channels, chErr] = useAsync<ChannelInfo[]>(getFanChannels, []);
  const [curves, cvErr] = useAsync<FanCurve[]>(getFanCurves, []);
  const error = chErr ?? cvErr;

  return (
    <div>
      <GatedNotice>
        Fan control is disabled — no channel has passed hardware validation, so every duty write is
        refused. Curves and channels below are the configuration model.
      </GatedNotice>
      {error && <section className="notice">{error}</section>}

      <h3 className="group-title">Channels</h3>
      <div className="grid">
        {(channels ?? []).map((c) => (
          <article key={c.id} className="card-nodata">
            <div className="card-head">
              <p className="muted">{c.label.toUpperCase()}</p>
              <span className={`chip ${c.validated ? 'chip-available' : 'chip-unsupported'}`}>
                {c.validated ? 'validated' : 'unvalidated'}
              </span>
            </div>
            <h2>
              {c.min_duty.toFixed(0)}–{c.max_duty.toFixed(0)}%
            </h2>
            <small>{c.allow_stop ? 'fan stop supported' : 'fan stop disabled'}</small>
          </article>
        ))}
      </div>

      <h3 className="group-title">Curve presets</h3>
      <div className="grid">
        {(curves ?? []).map((cv) => (
          <article key={cv.id}>
            <div className="card-head">
              <p className="muted">{cv.name.toUpperCase()}</p>
              <span className="chip">{cv.source_policy}</span>
            </div>
            <CurveSvg curve={cv} />
            <small>
              min {cv.min_duty.toFixed(0)}% · hysteresis {cv.hysteresis_c}°C · ramp ↑
              {cv.ramp_up_pct_per_s}/s ↓{cv.ramp_down_pct_per_s}/s
            </small>
          </article>
        ))}
      </div>
    </div>
  );
}

// --- Lighting ---

const EFFECT_PRESETS: { label: string; effect: Effect }[] = [
  { label: 'Static red', effect: { kind: 'static', color: { r: 220, g: 40, b: 40 } } },
  { label: 'Color cycle', effect: { kind: 'color_cycle', speed: 5, brightness: 100 } },
  { label: 'Breathing', effect: { kind: 'breathing', color: { r: 80, g: 160, b: 255 }, speed: 4 } },
  {
    label: 'Gradient',
    effect: {
      kind: 'gradient',
      colors: [
        { r: 255, g: 0, b: 0 },
        { r: 0, g: 0, b: 255 },
      ],
      speed: 3,
    },
  },
  { label: 'Off', effect: { kind: 'off' } },
];

function rgbCss(c: Rgb): string {
  return `rgb(${c.r}, ${c.g}, ${c.b})`;
}

export function LightingPanel() {
  const [zones, zErr] = useAsync<LightingZone[]>(getLightingZones, []);
  const [selected, setSelected] = useState(0);
  const [swatches, setSwatches] = useState<Rgb[]>([]);
  const [previewErr, setPreviewErr] = useState<string | null>(null);
  const ledCount = 16;

  useEffect(() => {
    if (!isTauri) return;
    previewEffect(EFFECT_PRESETS[selected].effect, ledCount)
      .then(setSwatches)
      .catch((e) => setPreviewErr(String(e)));
  }, [selected]);

  return (
    <div>
      <GatedNotice>
        Lighting writes are disabled. Each zone's electrical type is unverified (shown as
        <em> unknown</em>); writes stay refused until the physical header type is confirmed.
      </GatedNotice>
      {zErr && <section className="notice">{zErr}</section>}

      <h3 className="group-title">Zones</h3>
      <div className="grid">
        {(zones ?? []).map((z) => (
          <article key={z.id} className="card-nodata">
            <div className="card-head">
              <p className="muted">{z.name.toUpperCase()}</p>
              <span className="chip chip-unsupported">{z.electrical_type.replace(/_/g, ' ')}</span>
            </div>
            <h2 style={{ fontSize: 18 }}>{z.connector}</h2>
            <small>
              {z.led_count === null ? 'LED count unknown' : `${z.led_count} LEDs`} ·{' '}
              {z.supported_effects.join(', ')}
            </small>
          </article>
        ))}
      </div>

      <h3 className="group-title">Effect preview</h3>
      <div className="effect-controls">
        {EFFECT_PRESETS.map((p, i) => (
          <button
            key={p.label}
            className={`tab ${i === selected ? 'tab-active' : ''}`}
            onClick={() => setSelected(i)}
          >
            {p.label}
          </button>
        ))}
      </div>
      {previewErr ? (
        <section className="notice">{previewErr}</section>
      ) : (
        <div className="swatches">
          {swatches.map((c, i) => (
            <span key={i} className="swatch" style={{ background: rgbCss(c) }} />
          ))}
        </div>
      )}
      <small className="muted">
        Preview is computed by the effect engine (first frame) — it drives no hardware.
      </small>
    </div>
  );
}

// --- Profiles ---

function PlanView({ plan }: { plan: ApplyPlan }) {
  return (
    <div className="plan">
      {!plan.platform_compatible && (
        <section className="notice notice-warn">Not compatible with this platform.</section>
      )}
      {plan.missing_capabilities.length > 0 && (
        <small className="muted">
          Missing capabilities: {plan.missing_capabilities.join(', ')}
        </small>
      )}
      <ul className="plan-list">
        {plan.changes.map((c, i) => (
          <li key={i}>
            <span className={`chip ${c.supported ? 'chip-available' : 'chip-unsupported'}`}>
              {c.supported ? 'apply' : 'skip'}
            </span>{' '}
            <strong>{c.kind}</strong> {c.target} → {c.value}
            {c.reason ? <small className="muted"> — {c.reason}</small> : null}
          </li>
        ))}
      </ul>
    </div>
  );
}

export function ProfilesPanel() {
  const [profiles, pErr] = useAsync<Profile[]>(listProfiles, []);
  const [plans, setPlans] = useState<Record<string, ApplyPlan>>({});
  const [bundle, setBundle] = useState<string | null>(null);

  const preview = (id: string) => {
    previewProfile(id)
      .then((plan) => setPlans((prev) => ({ ...prev, [id]: plan })))
      .catch(() => {});
  };

  const dumpBundle = () => {
    getSupportBundle()
      .then((b) => setBundle(JSON.stringify(b, null, 2)))
      .catch((e) => setBundle(String(e)));
  };

  const anyUnsupported = useMemo(
    () => Object.values(plans).some((p) => p.changes.some((c) => !c.supported)),
    [plans],
  );

  return (
    <div>
      <GatedNotice>
        Previewing a profile is safe: it compares the profile with the current hardware and shows
        what <em>would</em> change. Nothing is applied — hardware writes require validated
        capabilities that don't exist yet.
      </GatedNotice>
      {pErr && <section className="notice">{pErr}</section>}

      <div className="grid">
        {(profiles ?? []).map((p) => (
          <article key={p.id}>
            <div className="card-head">
              <p className="muted">{p.name.toUpperCase()}</p>
              <span className="chip">{p.preferred_control_mode}</span>
            </div>
            <small>{p.description}</small>
            <div style={{ marginTop: 10 }}>
              <button className="tab" onClick={() => preview(p.id)}>
                Preview changes
              </button>
            </div>
            {plans[p.id] && <PlanView plan={plans[p.id]} />}
          </article>
        ))}
      </div>

      {anyUnsupported && (
        <small className="muted">
          Components marked “skip” are unsupported on current hardware and would be left unchanged.
        </small>
      )}

      <h3 className="group-title">Diagnostics</h3>
      <button className="tab" onClick={dumpBundle}>
        Generate support bundle
      </button>
      {bundle && <pre className="bundle">{bundle}</pre>}
    </div>
  );
}

// --- Sensors (HWiNFO Gadget Registry metadata) ---

import type { HWInfoInventory, HWInfoSensor, HWInfoSensorCategory } from './types';
import { getHWInfoSensors } from './api';

const HWINFO_CATEGORIES: HWInfoSensorCategory[] = [
  'Temperature',
  'Clock',
  'Utilization',
  'Voltage',
  'Current',
  'Power',
  'Fan',
  'Memory',
  'Storage',
  'Network',
  'Performance',
  'Other',
];

const CATEGORY_LABELS: Record<HWInfoSensorCategory, string> = {
  Temperature: 'Temperatures',
  Clock: 'Clocks & Frequencies',
  Utilization: 'Utilization',
  Voltage: 'Voltage',
  Current: 'Current',
  Power: 'Power',
  Fan: 'Fans & Cooling',
  Memory: 'Memory',
  Storage: 'Storage',
  Network: 'Network',
  Performance: 'Performance',
  Other: 'Other',
};

// Map HWiNFO metadata categories to live sensor categories
function mapHWInfoCategory(hwInfoCategory: HWInfoSensorCategory): SensorCategory | null {
  switch (hwInfoCategory) {
    case 'Temperature':
      return 'temperature';
    case 'Clock':
      return 'frequency';
    case 'Utilization':
      return 'utilization';
    case 'Voltage':
      return 'voltage';
    case 'Current':
      return 'utilization'; // Map to utilization as there's no current category
    case 'Power':
      return 'power';
    case 'Fan':
      return 'fan_speed';
    case 'Memory':
      return 'memory';
    case 'Storage':
      return 'storage_health';
    case 'Network':
      return 'utilization'; // Map to utilization as generic fallback
    case 'Performance':
      return 'utilization';
    case 'Other':
      return null;
    default:
      return null;
  }
}

// Format sensor value with unit
function formatSensorValue(value: number | null, unit: string): string {
  if (value === null) return '—';
  if (unit === '%') return `${value.toFixed(1)}%`;
  if (unit === 'C') return `${value.toFixed(1)}°C`;
  if (unit === 'MHz' || unit === 'GHz') return value >= 1000 ? `${(value / 1000).toFixed(2)} GHz` : `${value.toFixed(0)} MHz`;
  if (unit === 'V' || unit === 'mV') return `${value.toFixed(3)} V`;
  if (unit === 'W' || unit === 'mW') return `${value.toFixed(1)} W`;
  if (unit === 'A' || unit === 'mA') return `${value.toFixed(2)} A`;
  if (unit === 'RPM') return `${value.toFixed(0)} RPM`;
  if (unit === 'GB' || unit === 'MB' || unit === 'KB') return `${value.toFixed(1)} ${unit}`;
  return `${value.toFixed(2)} ${unit}`;
}

export function SensorsPanel() {
  const [inventory, invErr] = useAsync<HWInfoInventory>(getHWInfoSensors, []);
  const [snapshot, snapErr] = useAsync<Snapshot>(getSnapshot, []);
  const [selectedCategory, setSelectedCategory] = useState<HWInfoSensorCategory | 'All'>('All');
  const [searchQuery, setSearchQuery] = useState('');
  const [sortBy, setSortBy] = useState<'name' | 'device' | 'category'>('category');

  // Collect all sensors from all devices
  const allSensors = useMemo(() => {
    if (!inventory) return [];
    const sensors: HWInfoSensor[] = [];
    Object.values(inventory.devices).forEach((device) => {
      Object.values(device.sensors).forEach((sensor) => {
        sensors.push(sensor);
      });
    });
    return sensors;
  }, [inventory]);

  // Map live VSB readings by device + label for matching
  const vsbReadingMap = useMemo(() => {
    if (!snapshot) return new Map();
    const map = new Map<string, SensorReading>();
    snapshot.readings
      .filter(r => r.source === 'hwinfo-vsb')
      .forEach(r => {
        // Key: device_id:name (e.g., "hwinfo.cpu__0__amd_ryzen:cpu__tctl__tdie")
        map.set(r.id, r);
      });
    return map;
  }, [snapshot]);

  // Create enhanced sensors with live values
  type EnhancedSensor = HWInfoSensor & { liveReading?: SensorReading };
  const enhancedSensors = useMemo(() => {
    return allSensors.map(sensor => {
      // Try to match by looking for VSB readings that likely correspond to this metadata entry
      let liveReading: SensorReading | undefined;

      if (snapshot) {
        const vsbReadings = snapshot.readings.filter(r => r.source === 'hwinfo-vsb');

        // Match heuristic: device type + sensor type + category similarity
        for (const reading of vsbReadings) {
          const deviceMatch = reading.device_id.toLowerCase().includes(
            sensor.device_id.substring(0, 1).toLowerCase()
          );
          const categoryMatch = mapHWInfoCategory(sensor.category) === reading.category;
          const nameMatch = reading.name.toLowerCase().includes(
            sensor.name.toLowerCase().substring(0, 3)
          );

          if (deviceMatch && categoryMatch && nameMatch) {
            liveReading = reading;
            break;
          }
        }
      }

      return { ...sensor, liveReading } as EnhancedSensor;
    });
  }, [allSensors, snapshot]);

  // Filter and sort sensors
  const filteredSensors = useMemo(() => {
    let filtered: EnhancedSensor[] = enhancedSensors;

    // Filter by category
    if (selectedCategory !== 'All') {
      filtered = filtered.filter((s) => s.category === selectedCategory);
    }

    // Filter by search query
    if (searchQuery.trim()) {
      const q = searchQuery.toLowerCase();
      filtered = filtered.filter(
        (s) =>
          s.name.toLowerCase().includes(q) ||
          s.device_id.toLowerCase().includes(q) ||
          s.type_prefix.toLowerCase().includes(q) ||
          s.liveReading?.name.toLowerCase().includes(q),
      );
    }

    // Sort
    filtered.sort((a, b) => {
      switch (sortBy) {
        case 'name':
          return a.name.localeCompare(b.name);
        case 'device':
          return a.device_id.localeCompare(b.device_id) || a.name.localeCompare(b.name);
        case 'category':
        default:
          return (
            a.category.localeCompare(b.category) ||
            a.device_id.localeCompare(b.device_id) ||
            a.name.localeCompare(b.name)
          );
      }
    });

    return filtered;
  }, [enhancedSensors, selectedCategory, searchQuery, sortBy]);

  // Count sensors by category
  const categoryCounts = useMemo(() => {
    const counts: Record<HWInfoSensorCategory, number> = {} as any;
    HWINFO_CATEGORIES.forEach((cat) => {
      counts[cat] = allSensors.filter((s) => s.category === cat).length;
    });
    return counts;
  }, [allSensors]);

  if (invErr) {
    return (
      <div>
        <section className="notice">
          <strong>HWiNFO metadata unavailable:</strong> {invErr}
        </section>
      </div>
    );
  }

  if (!inventory) {
    return <section className="notice">Loading HWiNFO sensor configuration…</section>;
  }

  const totalSensors = allSensors.length;
  const enabledSensors = allSensors.filter((s) => s.in_vsb).length;
  const deviceCount = Object.keys(inventory.devices).length;
  const liveReadingsCount = snapshot?.readings.filter(r => r.source === 'hwinfo-vsb').length || 0;
  const matchedReadings = enhancedSensors.filter(s => s.liveReading).length;
  const sensorsWithoutLive = totalSensors - matchedReadings;

  return (
    <div>
      {/* Header */}
      <section className="notice notice-info">
        <strong>HWiNFO Sensor Explorer — Live & Metadata</strong>
        <br />
        Configured sensors with live readings from HWiNFO Gadget Registry. Unmatched readings shown separately.
      </section>

      {/* Summary Stats */}
      <div className="hwinfo-summary">
        <div className="stat-row">
          <span className="stat-label">Configured sensors:</span>
          <span className="stat-val">{totalSensors}</span>
        </div>
        <div className="stat-row">
          <span className="stat-label">Live readings available:</span>
          <span className="stat-val">{liveReadingsCount}</span>
        </div>
        <div className="stat-row">
          <span className="stat-label">Successfully matched:</span>
          <span className="stat-val">{matchedReadings}</span>
        </div>
        <div className="stat-row">
          <span className="stat-label">Without live values:</span>
          <span className="stat-val">{sensorsWithoutLive}</span>
        </div>
      </div>

      {/* Controls */}
      <div className="hwinfo-controls">
        <input
          type="text"
          placeholder="Search sensor name, device, or type…"
          value={searchQuery}
          onChange={(e) => setSearchQuery(e.target.value)}
          className="search-input"
        />
        <div className="sort-controls">
          <label>
            Sort by:
            <select value={sortBy} onChange={(e) => setSortBy(e.target.value as any)}>
              <option value="category">Category</option>
              <option value="name">Name</option>
              <option value="device">Device</option>
            </select>
          </label>
        </div>
      </div>

      {/* Category Tabs */}
      <div className="category-tabs">
        <button
          className={`tab-label ${selectedCategory === 'All' ? 'active' : ''}`}
          onClick={() => setSelectedCategory('All')}
        >
          All ({totalSensors})
        </button>
        {HWINFO_CATEGORIES.map((cat) => (
          <button
            key={cat}
            className={`tab-label ${selectedCategory === cat ? 'active' : ''}`}
            onClick={() => setSelectedCategory(cat)}
          >
            {CATEGORY_LABELS[cat]} ({categoryCounts[cat]})
          </button>
        ))}
      </div>

      {/* Sensor Table */}
      <div className="hwinfo-table">
        {filteredSensors.length === 0 ? (
          <p className="muted">No sensors found.</p>
        ) : (
          <table>
            <thead>
              <tr>
                <th>Sensor</th>
                <th>Device</th>
                <th>Current Value</th>
                <th>Category</th>
                <th>Type</th>
                <th>Gadget</th>
              </tr>
            </thead>
            <tbody>
              {filteredSensors.map((sensor) => {
                const liveValue = sensor.liveReading;
                return (
                  <tr key={`${sensor.device_id}:${sensor.name}`}>
                    <td className="mono">{sensor.name}</td>
                    <td className="mono">{sensor.device_id}</td>
                    <td className={liveValue ? '' : 'muted'}>
                      {liveValue
                        ? `${formatSensorValue(liveValue.value, liveValue.unit)} ${liveValue.unit}`
                        : '—'}
                    </td>
                    <td>{CATEGORY_LABELS[sensor.category]}</td>
                    <td className="mono">{sensor.type_prefix}</td>
                    <td>{sensor.in_vsb ? '✓' : '—'}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </div>
    </div>
  );
}
