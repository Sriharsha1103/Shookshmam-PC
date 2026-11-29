//! Windows read-only sensor adapter (P1-04).
//!
//! Provides CPU/motherboard/GPU temperatures and fan speeds on Windows via WMI
//! (Windows Management Instrumentation) queries. Queries are executed via PowerShell,
//! which is built into all modern Windows systems.
//!
//! Also provides HWiNFO Gadget Registry (VSB) live sensor integration.
//!
//! **Design:** Sensors that the OS doesn't expose (e.g., GPU temps without vendor
//! drivers) are reported as `Unsupported`, never fabricated. Fan speeds are queried
//! where available; fans not exposed by the system are reported as unavailable.

use std::process::Command;
use std::sync::Mutex;

use serde_json;
use shookshmam_hardware_core::{now_unix_ms, HardwareError, SensorProvider};
use shookshmam_sensor_model::{DeviceDescriptor, DeviceKind, SensorCategory, SensorReading, SensorStatus};

pub mod adlx_provider;
pub mod hwinfo_vsb;
pub mod openrgb;
pub mod openrgb_fixtures;
pub mod openrgb_protocol;

pub const SOURCE: &str = "windows-sensors";
pub const HWINFO_VSB_SOURCE: &str = "hwinfo-vsb";

pub struct WindowsSensorProvider {
    cache: Mutex<Option<CachedSensors>>,
}

#[derive(Clone)]
struct CachedSensors {
    timestamp: i64,
    motherboard_temps: Vec<(String, f64)>,
    fan_speeds: Vec<(String, f64)>,
}

impl WindowsSensorProvider {
    pub fn new() -> Self {
        WindowsSensorProvider {
            cache: Mutex::new(None),
        }
    }

    /// Query WMI for motherboard temperatures and fan speeds. Caches for 1 second.
    fn get_sensors(&self) -> Result<CachedSensors, HardwareError> {
        let now = now_unix_ms();

        // Return cached data if fresh (within 1 second)
        if let Ok(cache) = self.cache.lock() {
            if let Some(cached) = cache.as_ref() {
                if now - cached.timestamp < 1000 {
                    return Ok(cached.clone());
                }
            }
        }

        // Query fresh data
        let motherboard_temps = query_motherboard_temps()
            .unwrap_or_default();
        let fan_speeds = query_fan_speeds()
            .unwrap_or_default();

        let sensors = CachedSensors {
            timestamp: now,
            motherboard_temps,
            fan_speeds,
        };

        let _ = self.cache.lock().map(|mut c| *c = Some(sensors.clone()));
        Ok(sensors)
    }
}

impl Default for WindowsSensorProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl SensorProvider for WindowsSensorProvider {
    fn provider_id(&self) -> &'static str {
        SOURCE
    }

    fn discover(&self) -> Result<Vec<DeviceDescriptor>, HardwareError> {
        // Always advertise board0 (motherboard sensors); we'll report Unsupported
        // for sensors that don't exist rather than failing discovery.
        Ok(vec![
            DeviceDescriptor {
                id: "board0".into(),
                name: "System Sensors (WMI)".into(),
                kind: DeviceKind::Motherboard,
                source: SOURCE.into(),
            },
        ])
    }

    fn read_snapshot(&self, device_id: &str) -> Result<Vec<SensorReading>, HardwareError> {
        match device_id {
            "board0" => {
                let sensors = self.get_sensors()?;
                let ts = now_unix_ms();
                let mut readings = Vec::new();

                // Motherboard/system component temperatures
                if sensors.motherboard_temps.is_empty() {
                    readings.push(SensorReading::without_value(
                        "sys.temp.motherboard",
                        "board0",
                        "Motherboard".to_string(),
                        SensorCategory::Temperature,
                        SOURCE,
                        SensorStatus::Unsupported,
                        ts,
                    ).with_note("WMI query returned no results (may need drivers or permissions)"));
                } else {
                    for (name, temp) in sensors.motherboard_temps {
                        readings.push(SensorReading::available(
                            format!("sys.temp.{}", slug(&name)),
                            "board0",
                            name,
                            SensorCategory::Temperature,
                            temp,
                            SOURCE,
                            ts,
                        ));
                    }
                }

                // Fan speeds
                if sensors.fan_speeds.is_empty() {
                    readings.push(SensorReading::without_value(
                        "sys.fan.motherboard",
                        "board0",
                        "Fans".to_string(),
                        SensorCategory::FanSpeed,
                        SOURCE,
                        SensorStatus::Unsupported,
                        ts,
                    ).with_note("WMI query returned no results"));
                } else {
                    for (name, rpm) in sensors.fan_speeds {
                        readings.push(SensorReading::available(
                            format!("sys.fan.{}", slug(&name)),
                            "board0",
                            name,
                            SensorCategory::FanSpeed,
                            rpm,
                            SOURCE,
                            ts,
                        ));
                    }
                }

                Ok(readings)
            }
            _ => Err(HardwareError::DeviceUnavailable),
        }
    }
}

/// Query WMI for motherboard/CPU temperatures via PowerShell.
/// Returns list of (sensor_name, temperature_celsius).
fn query_motherboard_temps() -> Result<Vec<(String, f64)>, HardwareError> {
    let output = Command::new("powershell")
        .args(&[
            "-NoProfile",
            "-Command",
            "Get-WmiObject MSAcpi_ThermalZoneTemperature -Namespace \"root/wmi\" -ErrorAction SilentlyContinue | Select-Object InstanceName, @{Name='Temp';Expression={($_.CurrentTemperature-2732)/10}} | ConvertTo-Json",
        ])
        .output()
        .map_err(|e| HardwareError::Io(format!("PowerShell exec failed: {}", e)))?;

    if !output.status.success() {
        return Ok(Vec::new()); // No thermal zones found; return empty list (not an error)
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|e| HardwareError::Io(format!("UTF-8 decode: {}", e)))?;

    parse_json_objects(&stdout, "InstanceName", "Temp")
}

/// Query WMI for fan speeds via PowerShell.
/// Returns list of (fan_name, rpm).
fn query_fan_speeds() -> Result<Vec<(String, f64)>, HardwareError> {
    let output = Command::new("powershell")
        .args(&[
            "-NoProfile",
            "-Command",
            "Get-WmiObject Win32_Fan -ErrorAction SilentlyContinue | Select-Object Name, CurrentSpeed | ConvertTo-Json",
        ])
        .output()
        .map_err(|e| HardwareError::Io(format!("PowerShell exec failed: {}", e)))?;

    if !output.status.success() {
        return Ok(Vec::new());
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|e| HardwareError::Io(format!("UTF-8 decode: {}", e)))?;

    // Parse and filter out zero/null speeds.
    parse_json_objects(&stdout, "Name", "CurrentSpeed")
        .map(|mut results| {
            results.retain(|(_, speed)| *speed > 0.0);
            results
        })
}

/// Query WMI for CPU model name via PowerShell.
/// Returns the CPU model (e.g., "AMD Ryzen 5 5600G").
/// Trims whitespace and returns a clean model name.
fn query_cpu_model() -> Result<String, HardwareError> {
    let output = Command::new("powershell")
        .args(&[
            "-NoProfile",
            "-Command",
            "Get-WmiObject Win32_Processor -ErrorAction SilentlyContinue | Select-Object -First 1 Name | ConvertTo-Json",
        ])
        .output()
        .map_err(|e| HardwareError::Io(format!("PowerShell exec failed: {}", e)))?;

    // Don't check status - WMI might succeed but PowerShell status can be false for other reasons
    let stdout = String::from_utf8(output.stdout)
        .map_err(|e| HardwareError::Io(format!("UTF-8 decode: {}", e)))?;

    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Err(HardwareError::Io("Empty WMI response".into()));
    }

    // Try parsing as JSON first
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(name) = value.get("Name") {
            if let Some(name_str) = name.as_str() {
                let cleaned = name_str.trim().to_string();
                if !cleaned.is_empty() {
                    return Ok(cleaned);
                }
            }
        }
    }

    // Fallback: if it's just plain text, use it directly (sometimes WMI returns unquoted)
    let cleaned = trimmed.trim_matches('"').trim().to_string();
    if !cleaned.is_empty() && (cleaned.to_lowercase().contains("ryzen") || cleaned.to_lowercase().contains("intel")) {
        return Ok(cleaned);
    }

    Err(HardwareError::Io("Could not parse CPU model from WMI".into()))
}

/// Parse PowerShell JSON output containing an array of objects or a single object.
/// Extracts field_name (string) and field_value (numeric) from each object.
/// Handles: empty input, single object `{...}`, and array `[{...}, ...]`.
/// Returns gracefully on malformed JSON, missing fields, or null values.
fn parse_json_objects(
    json: &str,
    field_name: &str,
    field_value: &str,
) -> Result<Vec<(String, f64)>, HardwareError> {
    let trimmed = json.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    let mut results = Vec::new();

    // Try to parse the JSON. If it fails, return empty list.
    // PowerShell status is already checked upstream, so a parse failure when status=0
    // is unusual but treated as "no sensors" rather than a fatal error.
    let value = match serde_json::from_str::<serde_json::Value>(trimmed) {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };

    // Handle both array and single object cases.
    let objects = if value.is_array() {
        value.as_array().unwrap().to_vec()
    } else if value.is_object() {
        vec![value]
    } else {
        return Ok(Vec::new());
    };

    // Extract fields from each object.
    for obj in objects {
        if !obj.is_object() {
            continue;
        }

        // Extract the name (string field).
        let name = match obj.get(field_name) {
            Some(v) if v.is_string() => v.as_str().unwrap_or("").to_string(),
            _ => continue, // Skip if field missing or not a string.
        };

        // Extract the numeric value.
        let value_num = match obj.get(field_value) {
            Some(v) if v.is_number() => {
                match v.as_f64() {
                    Some(f) if f.is_finite() => f,
                    _ => continue, // Skip if not a valid finite number.
                }
            }
            _ => continue, // Skip if field missing or not a number.
        };

        results.push((name, value_num));
    }

    Ok(results)
}

/// Slugify a sensor name into an id fragment.
fn slug(label: &str) -> String {
    label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_motherboard_sensors() {
        let p = WindowsSensorProvider::new();
        let devices = p.discover().unwrap();
        assert!(devices.iter().any(|d| d.id == "board0"));
    }

    #[test]
    fn slug_sanitizes_names() {
        assert_eq!(slug("CPU Temperature"), "cpu_temperature");
        assert_eq!(slug("Fan #1 Speed"), "fan__1_speed");
        assert_eq!(slug("_Leading/Trailing_"), "leading_trailing");
    }

    #[test]
    fn parses_single_thermal_zone() {
        let json = r#"{"InstanceName":"CPU","Temp":51.2}"#;
        let result = parse_json_objects(json, "InstanceName", "Temp").unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].0, "CPU");
        assert!((result[0].1 - 51.2).abs() < 0.01);
    }

    #[test]
    fn parses_array_of_thermal_zones() {
        let json = r#"[{"InstanceName":"CPU","Temp":51.2},{"InstanceName":"MB","Temp":48.5}]"#;
        let result = parse_json_objects(json, "InstanceName", "Temp").unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].0, "CPU");
        assert_eq!(result[1].0, "MB");
        assert!((result[0].1 - 51.2).abs() < 0.01);
        assert!((result[1].1 - 48.5).abs() < 0.01);
    }

    #[test]
    fn skips_objects_with_missing_fields() {
        let json = r#"[{"InstanceName":"CPU","Temp":51.2},{"InstanceName":"Missing"}]"#;
        let result = parse_json_objects(json, "InstanceName", "Temp").unwrap();
        // Should only include the first object (second lacks "Temp").
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].0, "CPU");
    }

    #[test]
    fn skips_null_values() {
        let json = r#"{"InstanceName":"CPU","Temp":null}"#;
        let result = parse_json_objects(json, "InstanceName", "Temp").unwrap();
        // Should skip because Temp is null, not a number.
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn handles_empty_input() {
        let json = "";
        let result = parse_json_objects(json, "InstanceName", "Temp").unwrap();
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn handles_whitespace_input() {
        let json = "   \n  \t  ";
        let result = parse_json_objects(json, "InstanceName", "Temp").unwrap();
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn handles_malformed_json_gracefully() {
        let json = r#"{invalid json}"#;
        let result = parse_json_objects(json, "InstanceName", "Temp").unwrap();
        // Malformed JSON is treated as "no sensors" (PowerShell status was 0 when this happened).
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn parses_fans_with_filtering() {
        let json = r#"[{"Name":"Fan 1","CurrentSpeed":2500},{"Name":"Fan 2","CurrentSpeed":0}]"#;
        let result = parse_json_objects(json, "Name", "CurrentSpeed").unwrap();
        // Both are present in parsed output.
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].0, "Fan 1");
        assert_eq!(result[0].1, 2500.0);
        // Note: filtering for speed > 0 happens in query_fan_speeds, not here.
    }

    #[test]
    fn parses_large_finite_numbers() {
        let json = r#"{"InstanceName":"CPU","Temp":1.7976931348623157e308}"#;
        let result = parse_json_objects(json, "InstanceName", "Temp").unwrap();
        // Large but finite numbers should parse.
        assert_eq!(result.len(), 1);
        assert!(result[0].1.is_finite());
    }
}

/// HWiNFO Gadget Registry (VSB) live sensor provider.
pub struct HWInfoVSBProvider {
    cache: Mutex<Option<CachedVSBSnapshot>>,
}

#[derive(Clone)]
struct CachedVSBSnapshot {
    timestamp: i64,
    snapshot: hwinfo_vsb::HWInfoVSBSnapshot,
}

impl HWInfoVSBProvider {
    pub fn new() -> Self {
        HWInfoVSBProvider {
            cache: Mutex::new(None),
        }
    }

    /// Discover or return cached VSB snapshot (caches for 1 second).
    fn get_snapshot(&self) -> Result<hwinfo_vsb::HWInfoVSBSnapshot, HardwareError> {
        let now = now_unix_ms();

        // Return cached data if fresh (within 1 second)
        if let Ok(cache) = self.cache.lock() {
            if let Some(cached) = cache.as_ref() {
                if now - cached.timestamp < 1000 {
                    return Ok(cached.snapshot.clone());
                }
            }
        }

        // Discover fresh snapshot
        let snapshot = hwinfo_vsb::discover_hwinfo_vsb()
            .map_err(|e| HardwareError::Io(e))?;

        let cached = CachedVSBSnapshot {
            timestamp: now,
            snapshot: snapshot.clone(),
        };

        let _ = self.cache.lock().map(|mut c| *c = Some(cached));
        Ok(snapshot)
    }
}

impl Default for HWInfoVSBProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl SensorProvider for HWInfoVSBProvider {
    fn provider_id(&self) -> &'static str {
        HWINFO_VSB_SOURCE
    }

    fn discover(&self) -> Result<Vec<DeviceDescriptor>, HardwareError> {
        // Try to get the snapshot to verify HWiNFO is available
        match self.get_snapshot() {
            Ok(snapshot) if !snapshot.readings.is_empty() => {
                let mut devices = vec![DeviceDescriptor {
                    id: "hwinfo-vsb-0".into(),
                    name: "HWiNFO Gadget Registry".into(),
                    kind: DeviceKind::Motherboard,
                    source: HWINFO_VSB_SOURCE.into(),
                }];

                // Also expose CPU as a stable device (for robust hardware identification)
                // The CPU model is sourced from Windows and embedded in the device name
                if let Ok(cpu_model) = query_cpu_model() {
                    devices.push(DeviceDescriptor {
                        id: "cpu0".into(),
                        name: format!("CPU ({})", cpu_model),
                        kind: DeviceKind::Cpu,
                        source: HWINFO_VSB_SOURCE.into(),
                    });
                }

                Ok(devices)
            }
            Ok(_) => {
                // VSB available but no readings yet
                Err(HardwareError::Io("HWiNFO VSB available but no readings discovered".into()))
            }
            Err(e) => Err(e), // e is already a HardwareError
        }
    }

    fn read_snapshot(&self, device_id: &str) -> Result<Vec<SensorReading>, HardwareError> {
        // Handle stable CPU device (independent of editable sensor names)
        if device_id == "cpu0" {
            // Return CPU-specific readings from HWiNFO with stable device identity
            let snapshot = self.get_snapshot()?;
            let ts = now_unix_ms();
            let mut readings = Vec::new();
            let cpu_model = query_cpu_model().ok();

            for vsb_reading in &snapshot.readings {
                let id_lower = (vsb_reading.sensor).to_lowercase();
                // Filter for CPU readings only
                if !id_lower.starts_with("cpu") {
                    continue;
                }

                let category = match vsb_reading.guess_category() {
                    "temperature" => SensorCategory::Temperature,
                    "frequency" => SensorCategory::Frequency,
                    "utilization" => SensorCategory::Utilization,
                    "voltage" => SensorCategory::Voltage,
                    "power" => SensorCategory::Power,
                    "fan_speed" => SensorCategory::FanSpeed,
                    "memory" => SensorCategory::Memory,
                    "storage_health" => SensorCategory::StorageHealth,
                    _ => SensorCategory::Utilization,
                };

                let sensor_id = format!(
                    "hwinfo.{}.{}",
                    slug(&vsb_reading.sensor),
                    slug(&vsb_reading.label)
                );

                // Include CPU model in sensor name for stable identification
                let sensor_name = if let Some(ref model) = cpu_model {
                    format!("{}: {}: {}", vsb_reading.sensor, model, vsb_reading.label)
                } else {
                    format!("{}: {}", vsb_reading.sensor, vsb_reading.label)
                };

                if let Some(numeric) = vsb_reading.numeric_value {
                    readings.push(SensorReading::available(
                        sensor_id,
                        "cpu0",
                        sensor_name,
                        category,
                        numeric,
                        HWINFO_VSB_SOURCE,
                        ts,
                    ));
                } else {
                    readings.push(SensorReading::without_value(
                        sensor_id,
                        "cpu0",
                        sensor_name,
                        category,
                        HWINFO_VSB_SOURCE,
                        SensorStatus::Unavailable,
                        ts,
                    ).with_note(&format!("Could not parse numeric value from: {}", vsb_reading.value)));
                }
            }

            return Ok(readings);
        }

        if device_id != "hwinfo-vsb-0" {
            return Err(HardwareError::DeviceUnavailable);
        }

        let snapshot = self.get_snapshot()?;
        let ts = now_unix_ms();
        let mut readings = Vec::new();

        // Try to get CPU model once for all CPU readings
        let cpu_model = query_cpu_model().ok();

        for vsb_reading in &snapshot.readings {
            let category = match vsb_reading.guess_category() {
                "temperature" => SensorCategory::Temperature,
                "frequency" => SensorCategory::Frequency,
                "utilization" => SensorCategory::Utilization,
                "voltage" => SensorCategory::Voltage,
                "power" => SensorCategory::Power,
                "fan_speed" => SensorCategory::FanSpeed,
                "memory" => SensorCategory::Memory,
                "storage_health" => SensorCategory::StorageHealth,
                _ => SensorCategory::Utilization, // Default to utilization
            };

            let sensor_id = format!(
                "hwinfo.{}.{}",
                slug(&vsb_reading.sensor),
                slug(&vsb_reading.label)
            );

            // Include device name (hardware model) in the sensor name for UI access
            // Format: "Device: Label" e.g. "CPU [#0]: AMD Ryzen 5 5600G: CPU (Tctl/Tdie)"
            // If it's a CPU reading and doesn't already have a known CPU model, add one from Windows
            let sensor_name = if vsb_reading.sensor.to_lowercase().starts_with("cpu") && cpu_model.is_some() {
                let sensor_lower = vsb_reading.sensor.to_lowercase();
                // Check if sensor already contains a known CPU brand
                let has_model = sensor_lower.contains("ryzen") || sensor_lower.contains("intel")
                    || sensor_lower.contains("core") || sensor_lower.contains("amd");

                if has_model {
                    // Already has model in sensor field
                    format!("{}: {}", vsb_reading.sensor, vsb_reading.label)
                } else {
                    // Add CPU model from Windows
                    format!("{}: {}: {}", vsb_reading.sensor, cpu_model.as_ref().unwrap(), vsb_reading.label)
                }
            } else {
                format!("{}: {}", vsb_reading.sensor, vsb_reading.label)
            };

            if let Some(numeric) = vsb_reading.numeric_value {
                readings.push(SensorReading::available(
                    sensor_id,
                    "hwinfo-vsb-0",
                    sensor_name,
                    category,
                    numeric,
                    HWINFO_VSB_SOURCE,
                    ts,
                ));
            } else {
                readings.push(SensorReading::without_value(
                    sensor_id,
                    "hwinfo-vsb-0",
                    sensor_name,
                    category,
                    HWINFO_VSB_SOURCE,
                    SensorStatus::Unavailable,
                    ts,
                ).with_note(&format!("Could not parse numeric value from: {}", vsb_reading.value)));
            }
        }

        Ok(readings)
    }
}
