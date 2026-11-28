//! Live, cross-platform system telemetry via `sysinfo`.
//!
//! Provides REAL readings for CPU load/frequency and system memory on Windows
//! and Linux, plus any component temperatures the OS exposes.
//!
//! **Note on Windows:** CPU core temperatures are rarely available via the OS;
//! querying requires vendor-specific drivers (AMD Ryzen Master, NVIDIA NVML, etc.).
//! The `sysinfo` crate returns empty on most Windows systems. Such unsupported
//! sensors are reported with `Unsupported` status, never fabricated.
//!
//! Sensors the OS does not expose are reported as `Unsupported`, never fabricated.

use std::sync::Mutex;

use shookshmam_hardware_core::{now_unix_ms, HardwareError, SensorProvider};
use shookshmam_sensor_model::{
    DeviceDescriptor, DeviceKind, SensorCategory, SensorReading, SensorStatus,
};
use sysinfo::{Components, System};

pub const SOURCE: &str = "system";

pub struct SystemProvider {
    sys: Mutex<System>,
    cpu_brand: String,
    core_count: usize,
}

impl SystemProvider {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_all();
        sys.refresh_memory();
        let cpu_brand = sys
            .cpus()
            .first()
            .map(|c| c.brand().trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "CPU".to_string());
        let core_count = sys.cpus().len();
        SystemProvider { sys: Mutex::new(sys), cpu_brand, core_count }
    }
}

impl Default for SystemProvider {
    fn default() -> Self {
        Self::new()
    }
}

/// Slugify a component label into an id fragment.
fn slug(label: &str) -> String {
    label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

impl SensorProvider for SystemProvider {
    fn provider_id(&self) -> &'static str {
        SOURCE
    }

    fn discover(&self) -> Result<Vec<DeviceDescriptor>, HardwareError> {
        let dev = |id: &str, name: String, kind: DeviceKind| DeviceDescriptor {
            id: id.into(),
            name,
            kind,
            source: SOURCE.into(),
        };
        Ok(vec![
            dev("cpu0", self.cpu_brand.clone(), DeviceKind::Cpu),
            dev("mem0", "System Memory".into(), DeviceKind::Memory),
            dev("board0", "System Sensors".into(), DeviceKind::Motherboard),
        ])
    }

    fn read_snapshot(&self, device_id: &str) -> Result<Vec<SensorReading>, HardwareError> {
        let mut sys = self.sys.lock().map_err(|_| HardwareError::Io("sysinfo lock".into()))?;
        let ts = now_unix_ms();

        match device_id {
            "cpu0" => {
                sys.refresh_cpu_all();
                let usage = sys.global_cpu_usage() as f64;
                let freq = sys.cpus().iter().map(|c| c.frequency()).max().unwrap_or(0) as f64;
                let mut out = vec![SensorReading::available(
                    "cpu.utilization.total",
                    "cpu0",
                    "CPU Usage",
                    SensorCategory::Utilization,
                    usage,
                    SOURCE,
                    ts,
                )];
                if freq > 0.0 {
                    out.push(SensorReading::available(
                        "cpu.frequency.core",
                        "cpu0",
                        "CPU Clock",
                        SensorCategory::Frequency,
                        freq,
                        SOURCE,
                        ts,
                    ));
                }
                out.push(
                    SensorReading::available(
                        "cpu.cores",
                        "cpu0",
                        "Logical Cores",
                        SensorCategory::Utilization,
                        self.core_count as f64,
                        SOURCE,
                        ts,
                    )
                    .with_note("logical processor count"),
                );
                Ok(out)
            }
            "mem0" => {
                sys.refresh_memory();
                // sysinfo reports memory in bytes.
                let total = sys.total_memory() as f64;
                let used = sys.used_memory() as f64;
                let avail = sys.available_memory() as f64;
                Ok(vec![
                    SensorReading::available(
                        "mem.used",
                        "mem0",
                        "Memory Used",
                        SensorCategory::Memory,
                        used,
                        SOURCE,
                        ts,
                    ),
                    SensorReading::available(
                        "mem.total",
                        "mem0",
                        "Memory Total",
                        SensorCategory::Memory,
                        total,
                        SOURCE,
                        ts,
                    ),
                    SensorReading::available(
                        "mem.available",
                        "mem0",
                        "Memory Available",
                        SensorCategory::Memory,
                        avail,
                        SOURCE,
                        ts,
                    ),
                ])
            }
            "board0" => {
                // Component temperatures (where the OS exposes any). On Windows
                // this is often empty; that is reported honestly, not faked.
                let components = Components::new_with_refreshed_list();
                let mut out = Vec::new();
                for c in &components {
                    let label = c.label();
                    let id = format!("sys.temp.{}", slug(label));
                    match c.temperature() {
                        Some(t) if t.is_finite() => out.push(SensorReading::available(
                            id,
                            "board0",
                            label.to_string(),
                            SensorCategory::Temperature,
                            t as f64,
                            SOURCE,
                            ts,
                        )),
                        _ => out.push(SensorReading::without_value(
                            id,
                            "board0",
                            label.to_string(),
                            SensorCategory::Temperature,
                            SOURCE,
                            SensorStatus::Unsupported,
                            ts,
                        )),
                    }
                }
                Ok(out)
            }
            _ => Err(HardwareError::DeviceUnavailable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_cpu_and_memory() {
        let p = SystemProvider::new();
        let devices = p.discover().unwrap();
        assert!(devices.iter().any(|d| d.id == "cpu0"));
        assert!(devices.iter().any(|d| d.id == "mem0"));
    }

    #[test]
    fn reads_real_cpu_and_memory() {
        let p = SystemProvider::new();
        let cpu = p.read_snapshot("cpu0").unwrap();
        assert!(cpu.iter().all(|r| r.validate().is_ok()));
        assert!(cpu.iter().any(|r| r.id == "cpu.utilization.total"));

        let mem = p.read_snapshot("mem0").unwrap();
        let total = mem.iter().find(|r| r.id == "mem.total").unwrap();
        assert!(total.value.unwrap() > 0.0, "total memory should be positive");
    }
}
