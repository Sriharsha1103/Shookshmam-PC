//! HWiNFO Gadget Registry metadata discovery (Windows-only, read-only).
//!
//! Discovers configured sensors from HKCU:\Software\HWiNFO64\Sensors\.
//! This is metadata-only: no actual sensor values.

use std::collections::BTreeMap;

#[cfg(windows)]
use winreg::RegKey;
#[cfg(windows)]
use winreg::enums::HKEY_CURRENT_USER;

use serde::{Deserialize, Serialize};

/// HWiNFO sensor category based on type prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SensorCategory {
    Temperature,
    Clock,
    Utilization,
    Voltage,
    Current,
    Power,
    Fan,
    Memory,
    Storage,
    Network,
    Performance,
    Other,
}

impl SensorCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Temperature => "Temperatures",
            Self::Clock => "Clocks & Frequencies",
            Self::Utilization => "Utilization",
            Self::Voltage => "Voltage",
            Self::Current => "Current",
            Self::Power => "Power",
            Self::Fan => "Fans & Cooling",
            Self::Memory => "Memory",
            Self::Storage => "Storage",
            Self::Network => "Network",
            Self::Performance => "Performance",
            Self::Other => "Other",
        }
    }

    /// Classify a sensor based on its type prefix.
    pub fn from_type_prefix(prefix: &str) -> Self {
        match prefix {
            p if p.starts_with("Temp") => Self::Temperature,
            p if p.starts_with("Clock") => Self::Clock,
            p if p.starts_with("Usage") => Self::Utilization,
            p if p.starts_with("Volt") => Self::Voltage,
            p if p.starts_with("Current") => Self::Current,
            p if p.starts_with("Power") => Self::Power,
            p if p.starts_with("Fan") => Self::Fan,
            p if p.starts_with("Memory") => Self::Memory,
            p if p.starts_with("Storage") => Self::Storage,
            p if p.starts_with("Network") => Self::Network,
            p if p.starts_with("FPS") || p.starts_with("Frame") => Self::Performance,
            _ => Self::Other,
        }
    }
}

/// Metadata for a single configured sensor from the registry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HWInfoSensor {
    /// Original sensor name from registry (e.g., "Temp0", "Clock1").
    pub name: String,
    /// Device container this sensor belongs to (e.g., "E0001800_0").
    pub device_id: String,
    /// Classified sensor category.
    pub category: SensorCategory,
    /// Type prefix extracted from name (e.g., "Temp", "Clock").
    pub type_prefix: String,
    /// Sensor index (e.g., 0, 1, 128).
    pub index: u32,
    /// Display color (RGB as u32).
    pub color: u32,
    /// Whether enabled in VSB (Virtual Sensor Board).
    pub in_vsb: bool,
    /// Index in Virtual Sensor Board.
    pub vsb_idx: u32,
}

impl HWInfoSensor {
    /// Extract sensor index from name (e.g., "Temp128" -> 128).
    fn extract_index(name: &str) -> u32 {
        name.chars()
            .skip_while(|c| !c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .unwrap_or(0)
    }

    /// Extract type prefix from name (e.g., "Temp128" -> "Temp").
    fn extract_prefix(name: &str) -> String {
        name.chars()
            .take_while(|c| !c.is_ascii_digit())
            .collect()
    }

    /// Create sensor metadata from registry entry.
    pub fn from_registry(
        name: String,
        device_id: String,
        color: u32,
        in_vsb: bool,
        vsb_idx: u32,
    ) -> Self {
        let type_prefix = Self::extract_prefix(&name);
        let index = Self::extract_index(&name);
        let category = SensorCategory::from_type_prefix(&type_prefix);

        HWInfoSensor {
            name,
            device_id,
            category,
            type_prefix,
            index,
            color,
            in_vsb,
            vsb_idx,
        }
    }
}

/// HWiNFO device container discovered in the registry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HWInfoDevice {
    /// Device container ID (e.g., "E0001800_0").
    pub id: String,
    /// Sensors in this device, indexed by sensor name.
    pub sensors: BTreeMap<String, HWInfoSensor>,
}

impl HWInfoDevice {
    pub fn new(id: String) -> Self {
        HWInfoDevice {
            id,
            sensors: BTreeMap::new(),
        }
    }

    /// Add a sensor to this device.
    pub fn add_sensor(&mut self, sensor: HWInfoSensor) {
        self.sensors.insert(sensor.name.clone(), sensor);
    }

    /// Count sensors by category.
    pub fn count_by_category(&self) -> BTreeMap<SensorCategory, usize> {
        let mut counts = BTreeMap::new();
        for sensor in self.sensors.values() {
            *counts.entry(sensor.category).or_insert(0) += 1;
        }
        counts
    }
}

/// Complete HWiNFO Gadget metadata inventory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HWInfoInventory {
    /// All discovered devices, indexed by device ID.
    pub devices: BTreeMap<String, HWInfoDevice>,
    /// Timestamp when metadata was loaded.
    pub discovered_at: i64,
}

impl HWInfoInventory {
    pub fn new() -> Self {
        HWInfoInventory {
            devices: BTreeMap::new(),
            discovered_at: 0,
        }
    }

    /// Total sensor count.
    pub fn total_sensors(&self) -> usize {
        self.devices.values().map(|d| d.sensors.len()).sum()
    }

    /// Count sensors enabled in VSB.
    pub fn enabled_sensors(&self) -> usize {
        self.devices
            .values()
            .flat_map(|d| d.sensors.values())
            .filter(|s| s.in_vsb)
            .count()
    }

    /// Get all sensors sorted by category, then device, then name.
    pub fn all_sensors_sorted(&self) -> Vec<&HWInfoSensor> {
        let mut all: Vec<_> = self
            .devices
            .values()
            .flat_map(|d| d.sensors.values())
            .collect();
        all.sort_by(|a, b| {
            a.category
                .cmp(&b.category)
                .then_with(|| a.device_id.cmp(&b.device_id))
                .then_with(|| a.name.cmp(&b.name))
        });
        all
    }

    /// Count sensors by category.
    pub fn count_by_category(&self) -> BTreeMap<SensorCategory, usize> {
        let mut counts = BTreeMap::new();
        for sensor in self.all_sensors_sorted() {
            *counts.entry(sensor.category).or_insert(0) += 1;
        }
        counts
    }

    /// Add a device.
    pub fn add_device(&mut self, device: HWInfoDevice) {
        self.devices.insert(device.id.clone(), device);
    }
}

#[cfg(windows)]
/// Discover HWiNFO Gadget metadata from registry.
pub fn discover_hwinfo_metadata() -> Result<HWInfoInventory, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let sensors_path = r"Software\HWiNFO64\Sensors";

    let sensors_key = hkcu
        .open_subkey(sensors_path)
        .map_err(|e| format!("Cannot open HWiNFO64 registry: {}", e))?;

    let mut inventory = HWInfoInventory::new();
    inventory.discovered_at = crate::now_unix_ms();

    // Enumerate device containers.
    for device_name in sensors_key.enum_keys().filter_map(|r| r.ok()) {
        let device_key = sensors_key
            .open_subkey(&device_name)
            .map_err(|e| format!("Cannot open device {}: {}", device_name, e))?;

        let mut device = HWInfoDevice::new(device_name.clone());

        // Enumerate sensors within this device.
        for sensor_name in device_key.enum_keys().filter_map(|r| r.ok()) {
            let sensor_key = device_key
                .open_subkey(&sensor_name)
                .map_err(|e| format!("Cannot open sensor {}: {}", sensor_name, e))?;

            // Read metadata.
            let color: u32 = sensor_key
                .get_value("Color")
                .unwrap_or(0xFFFFFF);
            let in_vsb: u32 = sensor_key
                .get_value("InVSB")
                .unwrap_or(0);
            let vsb_idx: u32 = sensor_key
                .get_value("VSBidx")
                .unwrap_or(0);

            let sensor = HWInfoSensor::from_registry(
                sensor_name.clone(),
                device_name.clone(),
                color,
                in_vsb == 1,
                vsb_idx,
            );

            device.add_sensor(sensor);
        }

        inventory.add_device(device);
    }

    Ok(inventory)
}

#[cfg(not(windows))]
/// Stub for non-Windows platforms.
pub fn discover_hwinfo_metadata() -> Result<HWInfoInventory, String> {
    Err("HWiNFO is Windows-only".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_category_classification() {
        assert_eq!(
            SensorCategory::from_type_prefix("Temp0"),
            SensorCategory::Temperature
        );
        assert_eq!(
            SensorCategory::from_type_prefix("Clock1"),
            SensorCategory::Clock
        );
        assert_eq!(
            SensorCategory::from_type_prefix("Usage0"),
            SensorCategory::Utilization
        );
        assert_eq!(
            SensorCategory::from_type_prefix("Volt2"),
            SensorCategory::Voltage
        );
        assert_eq!(
            SensorCategory::from_type_prefix("Power3"),
            SensorCategory::Power
        );
        assert_eq!(
            SensorCategory::from_type_prefix("Fan0"),
            SensorCategory::Fan
        );
        assert_eq!(
            SensorCategory::from_type_prefix("Unknown99"),
            SensorCategory::Other
        );
    }

    #[test]
    fn test_index_extraction() {
        assert_eq!(HWInfoSensor::extract_index("Temp0"), 0);
        assert_eq!(HWInfoSensor::extract_index("Temp128"), 128);
        assert_eq!(HWInfoSensor::extract_index("Clock135"), 135);
        assert_eq!(HWInfoSensor::extract_index("Invalid"), 0);
    }

    #[test]
    fn test_prefix_extraction() {
        assert_eq!(HWInfoSensor::extract_prefix("Temp0"), "Temp");
        assert_eq!(HWInfoSensor::extract_prefix("Clock135"), "Clock");
        assert_eq!(HWInfoSensor::extract_prefix("Power41"), "Power");
    }

    #[test]
    fn test_sensor_creation() {
        let sensor = HWInfoSensor::from_registry(
            "Temp128".to_string(),
            "E0001800_0".to_string(),
            0xFF0000,
            true,
            132,
        );
        assert_eq!(sensor.name, "Temp128");
        assert_eq!(sensor.device_id, "E0001800_0");
        assert_eq!(sensor.category, SensorCategory::Temperature);
        assert_eq!(sensor.type_prefix, "Temp");
        assert_eq!(sensor.index, 128);
        assert_eq!(sensor.in_vsb, true);
        assert_eq!(sensor.vsb_idx, 132);
    }

    #[test]
    fn test_inventory_aggregation() {
        let mut inv = HWInfoInventory::new();
        let mut dev = HWInfoDevice::new("E0001800_0".to_string());

        dev.add_sensor(HWInfoSensor::from_registry(
            "Temp0".to_string(),
            "E0001800_0".to_string(),
            0xFF0000,
            true,
            126,
        ));
        dev.add_sensor(HWInfoSensor::from_registry(
            "Clock0".to_string(),
            "E0001800_0".to_string(),
            0x00FF00,
            true,
            160,
        ));

        inv.add_device(dev);

        assert_eq!(inv.total_sensors(), 2);
        assert_eq!(inv.enabled_sensors(), 2);

        let counts = inv.count_by_category();
        assert_eq!(counts.get(&SensorCategory::Temperature), Some(&1));
        assert_eq!(counts.get(&SensorCategory::Clock), Some(&1));
    }
}
