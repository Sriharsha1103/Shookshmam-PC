import React, { useEffect, useMemo, useState } from 'react';
import type {
  ApplyPlan,
  ChannelInfo,
  DeviceRecord,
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
  discoverRgbDevices,
  getFanChannels,
  getFanCurves,
  getLightingZones,
  getSupportBundle,
  isTauri,
  listProfiles,
  previewEffect,
  previewProfile,
  getSnapshot,
  setRgbColor,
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
  const [devices, devErr] = useAsync<DeviceRecord[]>(discoverRgbDevices, []);
  const [selectedDeviceId, setSelectedDeviceId] = useState<string | null>(null);
  const [selectedZoneId, setSelectedZoneId] = useState<number | null>(null);
  const [color, setColor] = useState({ r: 255, g: 0, b: 0 });
  const [loading, setLoading] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const selectedDevice = devices?.find((d) => d.id === selectedDeviceId);
  const selectedZone = selectedDevice?.rgb_details?.zones.find((z) => z.id === selectedZoneId);

  const handleApplyColor = async () => {
    if (!selectedDevice || selectedZone === undefined) return;

    setLoading(true);
    setMessage(null);
    setError(null);

    try {
      // Extract device_id from "openrgb:1:..." format
      const parts = selectedDevice.id.split(':');
      if (parts.length < 2 || parts[0] !== 'openrgb') {
        throw new Error('Invalid device ID format');
      }
      const deviceNum = parseInt(parts[1], 10);
      if (isNaN(deviceNum)) {
        throw new Error('Could not parse device number from ID');
      }

      const result = await setRgbColor(deviceNum, selectedZone.id, selectedZone.led_count, color.r, color.g, color.b);
      setMessage(result);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  };

  if (devErr && !devices) {
    return (
      <div>
        <section className="notice notice-error">
          <strong>Device discovery failed:</strong> {devErr}
        </section>
      </div>
    );
  }

  return (
    <div>
      <GatedNotice>
        Select an RGB device and zone to change lighting. Changes apply immediately to the hardware.
      </GatedNotice>

      {error && <section className="notice notice-error">{error}</section>}
      {message && <section className="notice" style={{ color: '#6fd3a0' }}>{message}</section>}

      <h3 className="group-title">RGB Control</h3>

      <div style={{ display: 'grid', gap: '1rem', marginBottom: '1.5rem' }}>
        {/* Device Selector */}
        <div>
          <label>
            <strong>Device</strong>
            <select
              value={selectedDeviceId || ''}
              onChange={(e) => {
                setSelectedDeviceId(e.target.value || null);
                setSelectedZoneId(null);
              }}
              style={{ width: '100%', padding: '0.5rem', marginTop: '0.3rem' }}
            >
              <option value="">Select a device...</option>
              {(devices || []).map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name} ({d.vendor || 'Unknown'})
                </option>
              ))}
            </select>
          </label>
        </div>

        {/* Zone Selector */}
        {selectedDevice?.rgb_details && selectedDevice.rgb_details.zones.length > 0 && (
          <div>
            <label>
              <strong>Zone</strong>
              <select
                value={selectedZoneId ?? ''}
                onChange={(e) => setSelectedZoneId(parseInt(e.target.value, 10))}
                style={{ width: '100%', padding: '0.5rem', marginTop: '0.3rem' }}
              >
                <option value="">Select a zone...</option>
                {selectedDevice.rgb_details.zones.map((z) => (
                  <option key={z.id} value={z.id}>
                    {z.name} ({z.led_count} LEDs)
                  </option>
                ))}
              </select>
            </label>
          </div>
        )}

        {/* Color Picker */}
        {selectedZone && (
          <div>
            <label>
              <strong>Color</strong>
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(3, 1fr)', gap: '0.5rem', marginTop: '0.5rem' }}>
                <div>
                  <label>
                    Red
                    <input
                      type="range"
                      min="0"
                      max="255"
                      value={color.r}
                      onChange={(e) => setColor({ ...color, r: parseInt(e.target.value, 10) })}
                      style={{ width: '100%' }}
                    />
                    <small>{color.r}</small>
                  </label>
                </div>
                <div>
                  <label>
                    Green
                    <input
                      type="range"
                      min="0"
                      max="255"
                      value={color.g}
                      onChange={(e) => setColor({ ...color, g: parseInt(e.target.value, 10) })}
                      style={{ width: '100%' }}
                    />
                    <small>{color.g}</small>
                  </label>
                </div>
                <div>
                  <label>
                    Blue
                    <input
                      type="range"
                      min="0"
                      max="255"
                      value={color.b}
                      onChange={(e) => setColor({ ...color, b: parseInt(e.target.value, 10) })}
                      style={{ width: '100%' }}
                    />
                    <small>{color.b}</small>
                  </label>
                </div>
              </div>
              <div
                style={{
                  width: '100%',
                  height: '40px',
                  backgroundColor: `rgb(${color.r}, ${color.g}, ${color.b})`,
                  borderRadius: '4px',
                  marginTop: '0.5rem',
                  border: '1px solid #666',
                }}
              />
            </label>
          </div>
        )}

        {/* Apply Button */}
        {selectedZone && (
          <button
            onClick={handleApplyColor}
            disabled={loading}
            style={{
              padding: '0.75rem',
              backgroundColor: loading ? '#555' : '#6fd3a0',
              color: '#fff',
              border: 'none',
              borderRadius: '4px',
              cursor: loading ? 'not-allowed' : 'pointer',
              fontWeight: 500,
              fontSize: '1em',
            }}
          >
            {loading ? 'Applying...' : 'Apply Color'}
          </button>
        )}
      </div>

      {!selectedDevice && devices && devices.length === 0 && (
        <section className="notice">
          No RGB devices discovered. Make sure OpenRGB is running at 127.0.0.1:6742
        </section>
      )}

      {selectedDevice && (!selectedDevice.rgb_details || selectedDevice.rgb_details.zones.length === 0) && (
        <section className="notice">
          No zones available for this device.
        </section>
      )}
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

// --- Devices (RGB Discovery) ---

function classifyDevice(name: string, vendor: string, device_type: string): { type: string; icon: string } {
  const nameLower = (name || '').toLowerCase();
  const vendorLower = (vendor || '').toLowerCase();
  const combined = `${nameLower} ${vendorLower}`;

  // Motherboard
  if (combined.includes('motherboard') || combined.includes('prime') || combined.includes('aura')) {
    return { type: 'Motherboard', icon: '🖥️' };
  }

  // Keyboard
  if (combined.includes('keyboard') || combined.includes('keychron')) {
    return { type: 'Keyboard', icon: '⌨️' };
  }

  // Mouse
  if (combined.includes('mouse') || combined.includes('rodent')) {
    return { type: 'Mouse', icon: '🖱️' };
  }

  // Headset/Audio
  if (combined.includes('headset') || combined.includes('headphone') || combined.includes('audio')) {
    return { type: 'Headset', icon: '🎧' };
  }

  // Fan/Cooler
  if (combined.includes('fan') || combined.includes('cooler') || combined.includes('pump')) {
    return { type: 'Cooler', icon: '❄️' };
  }

  // GPU
  if (combined.includes('gpu') || combined.includes('graphics') || combined.includes('radeon')) {
    return { type: 'Graphics Card', icon: '🎮' };
  }

  // Case/LED Controller
  if (combined.includes('case') || combined.includes('controller') || combined.includes('hub')) {
    return { type: 'Controller', icon: '🎛️' };
  }

  // Fallback
  return { type: 'RGB Device', icon: '💡' };
}

function DeviceCard({ device }: { device: DeviceRecord }) {
  const [expanded, setExpanded] = useState(false);
  const hasDetails = device.rgb_details && device.rgb_details.zones.length > 0;
  const { type: deviceType, icon } = classifyDevice(device.name, device.vendor || '', device.device_type);

  const isConnected = device.connection === 'Connected';
  const totalLeds = device.rgb_details?.zones.reduce((sum, z) => sum + z.led_count, 0) || 0;

  return (
    <article className={isConnected ? '' : 'card-nodata'} style={{
      borderLeft: isConnected ? '4px solid #6fd3a0' : '4px solid #666',
    }}>
      <div
        className="card-head"
        style={{ marginBottom: '0.75rem' }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', flex: 1 }}>
          <span style={{ fontSize: '1.2em' }}>{icon}</span>
          <div>
            <p className="muted" style={{ margin: '0 0 0.2rem 0' }}>{device.name.toUpperCase()}</p>
            <small style={{ opacity: 0.7 }}>{deviceType}</small>
          </div>
        </div>
        <span
          className={`chip chip-${isConnected ? 'available' : 'unavailable'}`}
          style={{
            backgroundColor: isConnected ? '#4a6e5c' : '#5a4a4a',
            color: '#fff',
            cursor: 'default',
            pointerEvents: 'none',
          }}
        >
          {isConnected ? '● Connected' : 'Disconnected'}
        </span>
      </div>

      <div style={{ marginBottom: '0.75rem' }}>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(2, 1fr)', gap: '0.75rem' }}>
          {device.vendor && (
            <small style={{ opacity: 0.8 }}>
              <strong>Vendor:</strong> {device.vendor}
            </small>
          )}
          {totalLeds > 0 && (
            <small style={{ opacity: 0.8 }}>
              <strong>LEDs:</strong> {totalLeds}
            </small>
          )}
          {device.rgb_details?.zones.length ? (
            <small style={{ opacity: 0.8 }}>
              <strong>Zones:</strong> {device.rgb_details.zones.length}
            </small>
          ) : null}
          {device.firmware && (
            <small style={{ opacity: 0.8 }}>
              <strong>Firmware:</strong> {device.firmware}
            </small>
          )}
        </div>
      </div>

      {device.product && (
        <small style={{ display: 'block', opacity: 0.7, marginBottom: '0.5rem' }}>
          {device.product}
        </small>
      )}

      {hasDetails && (
        <div
          onClick={() => setExpanded(!expanded)}
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: '0.5rem',
            marginTop: '0.75rem',
            paddingTop: '0.75rem',
            borderTop: '1px solid rgba(111, 211, 160, 0.2)',
            cursor: 'pointer',
            color: '#6fd3a0',
            fontSize: '0.9em',
            userSelect: 'none',
          }}
        >
          <span>{expanded ? '▼' : '▶'}</span>
          <span>Details</span>
        </div>
      )}

      {expanded && device.rgb_details && (
        <div style={{ marginTop: '1rem', paddingTop: '1rem', borderTop: '1px solid #3a4450', opacity: 0.9 }}>
          {device.rgb_details.zones.length > 0 && (
            <div style={{ marginBottom: '1rem' }}>
              <h4 style={{ marginBottom: '0.75rem', fontSize: '0.95em', fontWeight: 600, color: '#6fd3a0' }}>
                Zones ({device.rgb_details.zones.length})
              </h4>
              <div style={{ display: 'grid', gap: '0.5rem', paddingLeft: '0.5rem' }}>
                {device.rgb_details.zones.map((zone) => (
                  <small key={zone.id} style={{ display: 'flex', justifyContent: 'space-between' }}>
                    <span>{zone.name}</span>
                    <span style={{ opacity: 0.7 }}>{zone.led_count} LED{zone.led_count !== 1 ? 's' : ''}</span>
                  </small>
                ))}
              </div>
            </div>
          )}

          {device.rgb_details.modes.length > 0 && (
            <div style={{ marginBottom: '1rem' }}>
              <h4 style={{ marginBottom: '0.75rem', fontSize: '0.95em', fontWeight: 600, color: '#6fd3a0' }}>
                Modes ({device.rgb_details.modes.length})
              </h4>
              <div style={{ display: 'grid', gap: '0.5rem', paddingLeft: '0.5rem' }}>
                {device.rgb_details.modes.slice(0, 8).map((mode) => (
                  <small key={mode.id} style={{ opacity: 0.8 }}>
                    {mode.name}
                  </small>
                ))}
                {device.rgb_details.modes.length > 8 && (
                  <small style={{ opacity: 0.6, fontStyle: 'italic' }}>
                    ...and {device.rgb_details.modes.length - 8} more
                  </small>
                )}
              </div>
            </div>
          )}

          <div style={{ marginTop: '1rem', paddingTop: '1rem', borderTop: '1px solid #3a4450' }}>
            <small style={{ opacity: 0.6, display: 'block', marginBottom: '0.3rem' }}>
              ID: <code style={{ fontSize: '0.8em' }}>{device.id}</code>
            </small>
            <small style={{ opacity: 0.6, display: 'block' }}>
              Provider: {device.provider}
            </small>
          </div>
        </div>
      )}
    </article>
  );
}

export function DevicesPanel() {
  const [devices, setDevices] = useState<DeviceRecord[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  const discoverDevices = async () => {
    if (loading) return; // Prevent duplicate concurrent requests
    setLoading(true);
    setError(null);
    try {
      if (!isTauri) {
        setError('Not running inside the Tauri shell.');
        setDevices([]);
        return;
      }
      const discovered = await discoverRgbDevices();
      setDevices(discovered);
    } catch (e) {
      setError(String(e));
      setDevices([]);
    } finally {
      setLoading(false);
    }
  };

  // Initial discovery on mount
  useEffect(() => {
    discoverDevices();
  }, []);

  // Determine UI state
  let state: 'unsupported' | 'loading' | 'error' | 'empty' | 'populated' = 'loading';
  if (!isTauri) state = 'unsupported';
  else if (error) state = 'error';
  else if (loading) state = 'loading';
  else if (!devices || devices.length === 0) state = 'empty';
  else state = 'populated';

  return (
    <div>
      <GatedNotice>
        Device discovery is read-only. No lighting controls are available. Device information is displayed for reference only.
      </GatedNotice>

      {state === 'unsupported' && (
        <section className="notice">
          <strong>Not running in Tauri.</strong> Device discovery is only available inside the Shookshmam PC application.
        </section>
      )}

      {state === 'error' && (
        <section className="notice notice-error">
          <strong>Discovery failed:</strong> {error}
        </section>
      )}

      {state === 'empty' && !loading && (
        <section className="notice">
          <strong>No devices discovered.</strong> OpenRGB may not be running, or no compatible devices were found.
        </section>
      )}

      <div className="controls" style={{ marginBottom: '1rem' }}>
        <button
          onClick={discoverDevices}
          disabled={loading}
          style={{
            padding: '0.5rem 1rem',
            backgroundColor: loading ? '#555' : '#6fd3a0',
            color: '#fff',
            border: 'none',
            borderRadius: '4px',
            cursor: loading ? 'not-allowed' : 'pointer',
            fontWeight: 500,
          }}
        >
          {loading ? 'Discovering...' : 'Refresh Devices'}
        </button>
      </div>

      {state === 'populated' && devices && devices.length > 0 && (
        <div>
          <h3 className="group-title">RGB Devices ({devices.length})</h3>
          <div className="grid">
            {devices.map((device) => (
              <DeviceCard key={device.id} device={device} />
            ))}
          </div>
        </div>
      )}

      {state === 'loading' && (
        <section style={{ textAlign: 'center', padding: '2rem', color: '#888' }}>
          Discovering devices...
        </section>
      )}
    </div>
  );
}
