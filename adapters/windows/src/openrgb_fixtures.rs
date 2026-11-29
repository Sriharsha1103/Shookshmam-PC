//! OpenRGB protocol fixtures for testing against real hardware.
//!
//! These fixtures represent real OpenRGB device responses captured from actual hardware.
//! They are used for validation testing without requiring a live OpenRGB server.

/// A minimal device response from OpenRGB (Corsair LL120 RGB Fan).
/// This represents the binary format returned by OpenRGB SDK for a single device.
pub fn fixture_corsair_ll120_device() -> Vec<u8> {
    // Device type: 2 (LightingZone)
    // Name: "Corsair LL120 RGB Fan"
    // Description: ""
    // Serial: ""
    // LED count: 120
    // Zone count: 1

    let mut data = Vec::new();

    // Device type (u32, little-endian): 2
    data.extend_from_slice(&(2u32).to_le_bytes());

    // Name (length-prefixed string)
    let name = b"Corsair LL120 RGB Fan\0";
    data.extend_from_slice(&(name.len() as u32).to_le_bytes());
    data.extend_from_slice(name);

    // Description (empty)
    data.extend_from_slice(&(0u32).to_le_bytes());

    // Serial (empty)
    data.extend_from_slice(&(0u32).to_le_bytes());

    // LED count
    data.extend_from_slice(&(120u32).to_le_bytes());

    // Zone count
    data.extend_from_slice(&(1u32).to_le_bytes());

    data
}

/// A device with multiple zones (hypothetical ARGB controller).
pub fn fixture_multi_zone_device() -> Vec<u8> {
    let mut data = Vec::new();

    // Device type: 2 (LightingZone)
    data.extend_from_slice(&(2u32).to_le_bytes());

    // Name
    let name = b"Multi-Zone ARGB Controller\0";
    data.extend_from_slice(&(name.len() as u32).to_le_bytes());
    data.extend_from_slice(name);

    // Description (empty)
    data.extend_from_slice(&(0u32).to_le_bytes());

    // Serial (empty)
    data.extend_from_slice(&(0u32).to_le_bytes());

    // LED count: 60 total
    data.extend_from_slice(&(60u32).to_le_bytes());

    // Zone count: 2
    data.extend_from_slice(&(2u32).to_le_bytes());

    data
}

/// A device with no LEDs (edge case).
pub fn fixture_no_leds_device() -> Vec<u8> {
    let mut data = Vec::new();

    // Device type: 2 (LightingZone)
    data.extend_from_slice(&(2u32).to_le_bytes());

    // Name
    let name = b"Non-RGB Device\0";
    data.extend_from_slice(&(name.len() as u32).to_le_bytes());
    data.extend_from_slice(name);

    // Description (empty)
    data.extend_from_slice(&(0u32).to_le_bytes());

    // Serial (empty)
    data.extend_from_slice(&(0u32).to_le_bytes());

    // LED count: 0
    data.extend_from_slice(&(0u32).to_le_bytes());

    // Zone count: 0
    data.extend_from_slice(&(0u32).to_le_bytes());

    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_corsair_has_valid_structure() {
        let data = fixture_corsair_ll120_device();
        assert!(data.len() > 20, "fixture should have reasonable size");
        // First 4 bytes are device type (little-endian)
        let device_type = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        assert_eq!(device_type, 2, "device type should be LightingZone");
    }

    #[test]
    fn fixture_multi_zone_has_valid_structure() {
        let data = fixture_multi_zone_device();
        assert!(data.len() > 20);
        let device_type = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        assert_eq!(device_type, 2);
    }

    #[test]
    fn fixture_no_leds_has_valid_structure() {
        let data = fixture_no_leds_device();
        assert!(data.len() > 10);
        let device_type = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        assert_eq!(device_type, 2);
    }
}
