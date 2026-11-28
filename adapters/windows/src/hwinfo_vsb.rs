//! HWiNFO Gadget Registry (VSB) live sensor reading (Windows-only, read-only).
//!
//! Discovers and reads live sensor values published by HWiNFO Gadget to the
//! Virtual Sensor Board (VSB) registry location: HKEY_CURRENT_USER\Software\HWiNFO64\VSB
//!
//! This is live data, not static metadata. Each sensor entry contains:
//! - Sensor{n}: Device identifier (e.g., "CPU [#0]: AMD Ryzen 5 5600G")
//! - Label{n}: Sensor description (e.g., "CPU (Tctl/Tdie)")
//! - Value{n}: Formatted value with units (e.g., "44.6 °C")
//! - ValueRaw{n}: Numeric value only (e.g., "44.6")
//! - Color{n}: Display color (e.g., "ff0000")

use std::collections::BTreeMap;

#[cfg(windows)]
use winreg::RegKey;
#[cfg(windows)]
use winreg::enums::HKEY_CURRENT_USER;

use serde::{Deserialize, Serialize};

/// A live sensor reading from HWiNFO VSB registry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HWInfoVSBReading {
    /// Index in VSB (n in Sensor{n})
    pub vsb_index: u32,
    /// Device identifier from registry (e.g., "CPU [#0]: AMD Ryzen 5 5600G")
    pub sensor: String,
    /// Sensor description/label (e.g., "CPU (Tctl/Tdie)")
    pub label: String,
    /// Formatted value with units (e.g., "44.6 °C")
    pub value: String,
    /// Numeric value only (e.g., "44.6")
    pub value_raw: String,
    /// Display color (e.g., "ff0000")
    pub color: String,
    /// Extracted numeric value
    pub numeric_value: Option<f64>,
    /// Extracted unit (e.g., "°C", "MHz", "V", "W", "RPM", "%")
    pub unit: Option<String>,
}

impl HWInfoVSBReading {
    /// Create a reading from registry values.
    pub fn from_registry(
        vsb_index: u32,
        sensor: String,
        label: String,
        value: String,
        value_raw: String,
        color: String,
    ) -> Self {
        // Parse numeric value and unit from the display string
        let (numeric_value, unit) = Self::parse_value_and_unit(&value, &value_raw);

        HWInfoVSBReading {
            vsb_index,
            sensor,
            label,
            value,
            value_raw,
            color,
            numeric_value,
            unit,
        }
    }

    /// Extract numeric value and unit from formatted value string.
    /// E.g., "44.6 °C" -> (44.6, "°C"), "3,856.7 MHz" -> (3856.7, "MHz")
    fn parse_value_and_unit(formatted: &str, raw: &str) -> (Option<f64>, Option<String>) {
        // Try to parse raw numeric value
        let numeric = raw
            .trim()
            .replace(',', "") // Handle locale-formatted numbers like "1,234"
            .parse::<f64>()
            .ok();

        // Extract unit from formatted string (everything after the number)
        let unit = if let Some(after_raw) = formatted.trim().strip_prefix(raw.trim()) {
            let trimmed = after_raw.trim().to_string();
            if trimmed.is_empty() { None } else { Some(trimmed) }
        } else {
            // Try stripping the numeric portion (accounting for locale)
            let stripped: String = formatted.trim().chars().skip_while(|c| {
                c.is_ascii_digit() || *c == ',' || *c == '.' || *c == '-' || c.is_whitespace()
            }).collect();
            if stripped.is_empty() { None } else { Some(stripped) }
        };

        (numeric, unit)
    }

    /// Classify unit into a standard category for the sensor model.
    pub fn classify_unit(&self) -> &'static str {
        match self.unit.as_deref() {
            Some("°C") => "C",
            Some("°F") => "F",
            Some("K") => "K",
            Some("MHz") => "MHz",
            Some("GHz") => "GHz",
            Some("%") => "%",
            Some("V") => "V",
            Some("mV") => "mV",
            Some("A") => "A",
            Some("mA") => "mA",
            Some("W") => "W",
            Some("mW") => "mW",
            Some("RPM") => "RPM",
            Some("GB") => "GB",
            Some("MB") => "MB",
            Some("KB") => "KB",
            Some("MB/s") => "MB/s",
            Some("KB/s") => "KB/s",
            Some("Gbps") => "Gbps",
            Some("FPS") => "FPS",
            _ => "unknown",
        }
    }

    /// Guess the sensor category based on label and unit.
    pub fn guess_category(&self) -> &'static str {
        let label_lower = self.label.to_lowercase();
        let unit_name = self.classify_unit();

        // Temperature sensors
        if label_lower.contains("temp")
            || label_lower.contains("therma")
            || unit_name == "C" || unit_name == "F" || unit_name == "K" {
            return "temperature";
        }

        // Frequency/Clock sensors
        if label_lower.contains("clock")
            || label_lower.contains("frequency")
            || label_lower.contains("mhz")
            || unit_name == "MHz" || unit_name == "GHz" {
            return "frequency";
        }

        // Utilization/Usage
        if label_lower.contains("usage")
            || label_lower.contains("utiliz")
            || label_lower.contains("load")
            || unit_name == "%" {
            return "utilization";
        }

        // Voltage
        if label_lower.contains("voltage")
            || label_lower.contains("volt")
            || unit_name == "V" || unit_name == "mV" {
            return "voltage";
        }

        // Power (prioritize over current since current is not a valid category)
        if label_lower.contains("power")
            || unit_name == "W" || unit_name == "mW" {
            return "power";
        }

        // Current - map to utilization (most generic compatible category)
        if label_lower.contains("current")
            || unit_name == "A" || unit_name == "mA" {
            return "utilization";
        }

        // Fan/RPM
        if label_lower.contains("fan")
            || label_lower.contains("rpm")
            || unit_name == "RPM" {
            return "fan_speed";
        }

        // Storage health
        if label_lower.contains("storage")
            || label_lower.contains("drive")
            || label_lower.contains("smart")
            || label_lower.contains("disk") {
            return "storage_health";
        }

        // Memory
        if label_lower.contains("memory")
            || label_lower.contains("vram")
            || unit_name == "GB" || unit_name == "MB" || unit_name == "KB" {
            return "memory";
        }

        "utilization"
    }
}

/// Complete VSB (Virtual Sensor Board) live readings snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HWInfoVSBSnapshot {
    /// All live readings from VSB
    pub readings: Vec<HWInfoVSBReading>,
    /// Timestamp when snapshot was taken (Unix milliseconds)
    pub snapshot_at: i64,
}

#[cfg(windows)]
/// Discover and read all live sensor values from HWiNFO VSB registry.
pub fn discover_hwinfo_vsb() -> Result<HWInfoVSBSnapshot, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let vsb_path = r"Software\HWiNFO64\VSB";

    let vsb_key = hkcu
        .open_subkey(vsb_path)
        .map_err(|e| format!("Cannot open HWiNFO64 VSB registry: {}", e))?;

    let mut readings = Vec::new();
    let mut seen_indices: std::collections::HashSet<u32> = std::collections::HashSet::new();

    // Enumerate all Sensor{n} entries to discover indices
    for prop_name in vsb_key.enum_values().filter_map(|r| r.ok()) {
        let prop = prop_name.0;
        if prop.starts_with("Sensor") {
            if let Some(idx_str) = prop.strip_prefix("Sensor") {
                if let Ok(idx) = idx_str.parse::<u32>() {
                    seen_indices.insert(idx);
                }
            }
        }
    }

    // Read values for each index
    for idx in seen_indices.into_iter() {
        let sensor_key = format!("Sensor{}", idx);
        let label_key = format!("Label{}", idx);
        let value_key = format!("Value{}", idx);
        let value_raw_key = format!("ValueRaw{}", idx);
        let color_key = format!("Color{}", idx);

        let sensor: String = vsb_key
            .get_value(&sensor_key)
            .unwrap_or_default();
        let label: String = vsb_key
            .get_value(&label_key)
            .unwrap_or_default();
        let value: String = vsb_key
            .get_value(&value_key)
            .unwrap_or_default();
        let value_raw: String = vsb_key
            .get_value(&value_raw_key)
            .unwrap_or_default();
        let color: String = vsb_key
            .get_value(&color_key)
            .unwrap_or_default();

        // Skip empty entries
        if sensor.is_empty() && label.is_empty() {
            continue;
        }

        let reading = HWInfoVSBReading::from_registry(idx, sensor, label, value, value_raw, color);
        readings.push(reading);
    }

    // Sort by index for consistent ordering
    readings.sort_by_key(|r| r.vsb_index);

    let snapshot = HWInfoVSBSnapshot {
        readings,
        snapshot_at: crate::now_unix_ms(),
    };

    Ok(snapshot)
}

#[cfg(not(windows))]
/// Stub for non-Windows platforms.
pub fn discover_hwinfo_vsb() -> Result<HWInfoVSBSnapshot, String> {
    Err("HWiNFO VSB is Windows-only".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_temperature() {
        let (val, unit) = HWInfoVSBReading::parse_value_and_unit("44.6 °C", "44.6");
        assert_eq!(val, Some(44.6));
        assert_eq!(unit, Some("°C".to_string()));
    }

    #[test]
    fn test_parse_frequency_with_comma() {
        let (val, unit) =
            HWInfoVSBReading::parse_value_and_unit("3,856.7 MHz", "3856.7");
        assert_eq!(val, Some(3856.7));
        assert_eq!(unit, Some("MHz".to_string()));
    }

    #[test]
    fn test_parse_percentage() {
        let (val, unit) = HWInfoVSBReading::parse_value_and_unit("23.7 %", "23.7");
        assert_eq!(val, Some(23.7));
        assert_eq!(unit, Some("%".to_string()));
    }

    #[test]
    fn test_parse_no_unit() {
        let (val, unit) = HWInfoVSBReading::parse_value_and_unit("2.0 ", "2.0");
        assert_eq!(val, Some(2.0));
        // Unit might be empty or whitespace, should be None or empty
    }

    #[test]
    fn test_category_temperature() {
        let reading = HWInfoVSBReading::from_registry(
            0,
            "CPU".to_string(),
            "CPU (Tctl/Tdie)".to_string(),
            "44.6 °C".to_string(),
            "44.6".to_string(),
            "ff0000".to_string(),
        );
        assert_eq!(reading.guess_category(), "temperature");
    }

    #[test]
    fn test_category_frequency() {
        let reading = HWInfoVSBReading::from_registry(
            0,
            "CPU".to_string(),
            "Core Clocks".to_string(),
            "3,856.7 MHz".to_string(),
            "3856.7".to_string(),
            "00ff00".to_string(),
        );
        assert_eq!(reading.guess_category(), "frequency");
    }

    #[test]
    fn test_category_utilization() {
        let reading = HWInfoVSBReading::from_registry(
            0,
            "CPU".to_string(),
            "Total CPU Usage".to_string(),
            "23.7 %".to_string(),
            "23.7".to_string(),
            "0000ff".to_string(),
        );
        assert_eq!(reading.guess_category(), "utilization");
    }
}

// Helper function for tests (Unix milliseconds)
#[cfg(windows)]
fn now_unix_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
