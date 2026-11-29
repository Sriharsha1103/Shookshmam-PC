//! Shared OpenRGB protocol implementation (platform-independent).
//!
//! This module contains the protocol frame parsing and device deserialization logic
//! that is shared across Windows, Linux, and macOS implementations.

use shookshmam_device_model::{
    Capability, DeviceRecord, DeviceType, ValidationStatus,
    LightingZone, LightingLED, LightingMode, RgbDeviceDetails,
};
use shookshmam_hardware_core::DeviceProviderError;

/// OpenRGB protocol commands
pub mod commands {
    pub const REQUEST_CONTROLLER_COUNT: u32 = 0;
    pub const REQUEST_CONTROLLER_DATA: u32 = 1;
    pub const REQUEST_PROTOCOL_VERSION: u32 = 40;
    pub const REQUEST_RGB_CONTROLLER_COUNT: u32 = 50;
    pub const REQUEST_RGB_CONTROLLER_DATA: u32 = 51;
}

/// Parse binary device data returned by OpenRGB into a DeviceRecord.
///
/// This function is shared across all platforms and handles the protocol
/// frame deserialization without platform-specific details.
pub fn parse_device_data(data: &[u8], device_id: u32, provider: &str, now_ms: i64) -> Result<DeviceRecord, DeviceProviderError> {
    if data.len() < 12 {
        return Err(DeviceProviderError::InvalidData("device data too short".to_string()));
    }

    let mut pos = 0;

    // Parse device type (u32)
    if data.len() < pos + 4 {
        return Err(DeviceProviderError::InvalidData("cannot read device type".to_string()));
    }
    let device_type_code = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
    pos += 4;

    // Parse name string (length-prefixed)
    if data.len() < pos + 4 {
        return Err(DeviceProviderError::InvalidData("cannot read name length".to_string()));
    }
    let name_len = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
    pos += 4;

    if data.len() < pos + name_len {
        return Err(DeviceProviderError::InvalidData("name data truncated".to_string()));
    }
    let name = String::from_utf8_lossy(&data[pos..pos + name_len])
        .trim_end_matches('\0')
        .to_string();
    pos += name_len;

    // Parse description string
    if data.len() < pos + 4 {
        return Err(DeviceProviderError::InvalidData("cannot read description length".to_string()));
    }
    let desc_len = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
    pos += 4;

    if data.len() < pos + desc_len {
        return Err(DeviceProviderError::InvalidData("description data truncated".to_string()));
    }
    let _description = String::from_utf8_lossy(&data[pos..pos + desc_len])
        .trim_end_matches('\0')
        .to_string();
    pos += desc_len;

    // Parse serial string
    if data.len() < pos + 4 {
        return Err(DeviceProviderError::InvalidData("cannot read serial length".to_string()));
    }
    let serial_len = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
    pos += 4;

    if data.len() < pos + serial_len {
        return Err(DeviceProviderError::InvalidData("serial data truncated".to_string()));
    }
    let _serial = String::from_utf8_lossy(&data[pos..pos + serial_len])
        .trim_end_matches('\0')
        .to_string();
    pos = pos + serial_len;

    // Parse LED count (u32)
    if data.len() < pos + 4 {
        return Err(DeviceProviderError::InvalidData("cannot read LED count".to_string()));
    }
    let led_count = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
    pos += 4;

    // Parse zone count (u32)
    if data.len() < pos + 4 {
        return Err(DeviceProviderError::InvalidData("cannot read zone count".to_string()));
    }
    let zone_count = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);

    // Build stable device ID
    let record_id = format!("openrgb:{}:{}", device_id, name.replace(' ', "_").to_lowercase());

    // Determine device type
    let device_type = match device_type_code {
        0 => DeviceType::Other,
        1 => DeviceType::Lcd,
        2 => DeviceType::LightingZone,
        3 => DeviceType::Fan,
        _ => DeviceType::Other,
    };

    let mut record = DeviceRecord::new(&record_id, &name, device_type, provider, now_ms);

    // Add LED count information to the name
    if led_count > 0 {
        record.name = format!("{} ({} LEDs)", record.name, led_count);
    }

    // Mark as connected
    record.connection = shookshmam_device_model::ConnectionState::Connected;

    // Report zone and LED information
    record.product = Some(format!("{} zones, {} LEDs", zone_count, led_count));

    // Create RGB details if there are zones or LEDs
    if zone_count > 0 || led_count > 0 {
        let mut zones = Vec::new();
        let mut leds = Vec::new();

        for zone_idx in 0..zone_count {
            zones.push(LightingZone {
                id: zone_idx,
                name: format!("Zone {}", zone_idx),
                zone_type: "Unknown".to_string(),
                led_count: 0,
                start_index: 0,
                is_matrix: false,
                matrix_width: None,
                matrix_height: None,
            });
        }

        for led_idx in 0..led_count {
            leds.push(LightingLED {
                index: led_idx,
                name: Some(format!("LED {}", led_idx)),
                zone_index: 0,
                x: None,
                y: None,
            });
        }

        let details = RgbDeviceDetails {
            zones,
            leds,
            modes: Vec::new(),
        };

        record = record.with_rgb_details(details);
    }

    // All OpenRGB discovery is read-only
    record = record.with_capability(Capability::RgbEffectWrite, ValidationStatus::Unvalidated);

    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic_device_data() {
        let mut data = Vec::new();
        data.extend_from_slice(&(2u32).to_le_bytes()); // device type
        data.extend_from_slice(&(5u32).to_le_bytes()); // name length
        data.extend_from_slice(b"Zone\0"); // name
        data.extend_from_slice(&(0u32).to_le_bytes()); // description length
        data.extend_from_slice(&(0u32).to_le_bytes()); // serial length
        data.extend_from_slice(&(60u32).to_le_bytes()); // LED count
        data.extend_from_slice(&(1u32).to_le_bytes()); // zone count

        let result = parse_device_data(&data, 0, "openrgb", 1000);
        assert!(result.is_ok());
        let record = result.unwrap();
        assert!(record.name.contains("Zone"));
        assert!(record.name.contains("60 LEDs"));
    }
}
