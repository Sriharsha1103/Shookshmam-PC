# OpenRGB Device Discovery — Architecture & Implementation

**Date**: 2026-11-28  
**Status**: Phase 2 Read-Only Implementation Complete  
**Platform Support**: Windows (Linux/macOS: not implemented; OpenRGB optional)

## 1. Overview

This document describes the OpenRGB device discovery integration in Shookshmam PC. The implementation is **strictly read-only**: it discovers RGB device capabilities and reports them to the application, but never changes lighting state, colors, or modes.

OpenRGB remains optional. The application functions normally when OpenRGB is not installed or running. No OpenRGB instance is launched by Shookshmam PC.

## 2. Architecture

### 2.1 Device Provider Trait

A new `DeviceProvider` trait was added to `shookshmam-hardware-core` alongside the existing `SensorProvider`:

```rust
pub trait DeviceProvider: Send + Sync {
    fn provider_id(&self) -> &'static str;
    fn min_interval_ms(&self) -> u64 { 5000 }
    fn discover(&self) -> Result<Vec<DeviceRecord>, DeviceProviderError>;
}
```

This trait is distinct from sensor reading; it focuses on device capabilities and topology.

### 2.2 Device Registry

A `DeviceRegistry` aggregates all device providers and isolates failures:

```rust
pub struct DeviceRegistry {
    providers: Vec<Box<dyn DeviceProvider>>,
}

impl DeviceRegistry {
    pub fn discover(&self, now_ms: i64) -> DeviceCollectResult;
}
```

**Isolation guarantees:**
- A failing provider does not abort discovery of others.
- A panicking provider is caught and isolated; panic does not propagate.
- Each provider contributes an isolated status report.

### 2.3 Device Record Model

Devices are represented as `DeviceRecord` (defined in `shookshmam-device-model`):

```rust
pub struct DeviceRecord {
    pub id: String,              // Stable logical identifier
    pub name: String,            // Display name
    pub device_type: DeviceType, // Controller, Fan, LCD, LightingZone, Other
    pub vendor: Option<String>,
    pub product: Option<String>,
    pub revision: Option<String>,
    pub firmware: Option<String>,
    pub connection: ConnectionState, // Connected, Disconnected, Unknown
    pub last_seen_unix_ms: i64,
    pub provider: String,        // e.g., "openrgb"
    pub capabilities: Vec<CapabilityState>,
}
```

**Capability safety rule (Phase 2 Spec §3):**  
All unknown capabilities default to `Unvalidated`, which blocks write operations. Only explicitly validated capabilities permit writes.

### 2.4 OpenRGB Adapter (Windows)

Located in `adapters/windows/src/openrgb.rs`, the `OpenRGBProvider` implements the `DeviceProvider` trait:

- **Provider ID**: `"openrgb"`
- **Min Interval**: 5000 ms (checks every 5 seconds at minimum)
- **Connection**: Localhost TCP, port 6742 (OpenRGB SDK default)
- **Connection Timeout**: 2 seconds
- **Read Timeout**: 5 seconds

**Behavior:**
- If OpenRGB server is not running: returns empty vector (not an error).
- If connection fails for other reasons: returns `DeviceProviderError::Io`.
- If discovery succeeds: returns list of discovered devices.

### 2.5 OpenRGB Protocol

The implementation uses the OpenRGB SDK binary protocol:

**Commands:**
- `REQUEST_CONTROLLER_COUNT` (0): Query number of devices.
- `REQUEST_CONTROLLER_DATA` (1): Query information for a specific device.

**Frame Format:**
```
[protocol_version: u32][command: u32][transaction_id: u32][data_len: u16][data: variable]
```

**Device Data Format:**
```
[device_type: u32]
[name_len: u32][name: string]
[desc_len: u32][description: string]
[serial_len: u32][serial: string]
[led_count: u32]
[zone_count: u32]
[zones: variable...]
```

Parsing preserves all original OpenRGB data; no missing fields are fabricated.

## 3. Device Discovery

### 3.1 Discovery Flow

1. **Connect**: TCP connection to localhost:6742 with 2-second timeout.
   - If timeout or connection refused: return empty vector (server not running).
   - If other error: return `DeviceProviderError::Io`.

2. **Query Count**: Send `REQUEST_CONTROLLER_COUNT`, read response.

3. **For Each Device**: Send `REQUEST_CONTROLLER_DATA(device_id)`, parse response.
   - Parse device type, name, LED count, zone count.
   - Assign stable device ID: `openrgb:<device_id>:<name>`.
   - Report capability: `RgbEffectWrite` (Unvalidated).

4. **Return**: List of discovered devices with stable IDs.

### 3.2 Stable Device Identification

Device IDs are stable and independent of enumeration order:

```
openrgb:0:device_name
```

Format: `<provider>:<openrgb_device_id>:<name_slug>`

Name is slugified (spaces → underscores, lowercase) to avoid conflicts in IDs.

### 3.3 Discovered Information

For each device, OpenRGB discovery reports:

| Field | Source | Usage |
|-------|--------|-------|
| ID | Computed stable ID | Device reference |
| Name | OpenRGB device_name | Display label |
| Device Type | OpenRGB device_type enum | Categorization |
| LED Count | OpenRGB led_count | Reported in name or product |
| Zone Count | OpenRGB zone_count | Reported in product field |
| Connection State | Inferred from successful query | Always Connected for discovered devices |
| Capability | Hardcoded | RgbEffectWrite (Unvalidated) |
| Provider | Hardcoded | "openrgb" |

## 4. Read-Only Enforcement

This implementation is structurally read-only:

**Allowed:**
- Establish TCP connection to OpenRGB server.
- Query device count.
- Query device data (name, type, LEDs, zones).
- Report discovered capabilities.
- Report diagnostics and connection status.

**Not Allowed (Not Implemented):**
- Send color updates.
- Change lighting modes.
- Modify brightness or speed.
- Apply profiles.
- Send any command-write that modifies device state.

**Structural Guarantees:**
- `DeviceProvider::discover()` accepts no write parameters.
- No write operation is exposed through the provider interface.
- OpenRGB connection is used only for query commands.

## 5. Error Handling & Diagnostics

### 5.1 Connection States

Reported for each provider:

| State | Meaning |
|-------|---------|
| `Connected` | Device successfully queried during this discovery pass |
| `Disconnected` | Device was previously seen but not in this pass (not used in discovery) |
| `Unknown` | No connection state information available |

For discovery-time devices, all are marked `Connected` if discovered.

### 5.2 Provider Diagnostics

Each provider reports status in `DeviceCollectResult`:

```rust
pub struct DeviceProviderStatus {
    pub provider_id: String,
    pub devices_found: usize,
    pub ok: bool,
    pub last_error: Option<String>,
}
```

Possible errors:

| Error | Meaning | Handling |
|-------|---------|----------|
| (empty vector) | Server not running | Not an error; normal state |
| `Unavailable` | Server unavailable or port in use | Retry on next poll |
| `Io(msg)` | TCP/socket error | Retry on next poll |
| `InvalidData(msg)` | Malformed protocol response | Retry on next poll |
| `ProtocolError(msg)` | Protocol-level issue | Retry on next poll |
| `Timeout` | Read/write operation timed out | Retry on next poll |

The registry does not consider an empty device list a failure if the connection succeeded.

## 6. Platform Support

### 6.1 Windows

**Status**: Implemented  
**Testing**: Unit tests for protocol parsing; no hardware validation yet  
**Limitations**: None documented

### 6.2 Linux

**Status**: Not implemented  
**Future**: OpenRGB is cross-platform; Linux support can be added using the same protocol over TCP  
**When**: When a Linux maintainer validates the protocol on hardware

### 6.3 macOS

**Status**: Not implemented  
**Future**: OpenRGB has minimal macOS support; adoption depends on community demand

## 7. Testing

### 7.1 Unit Tests

Included in `adapters/windows/src/openrgb.rs`:

- **Provider ID stability**: Provider ID is `"openrgb"`
- **Min interval**: Returns 5000 ms
- **Device data parsing**: Correctly parses binary device records
- **Connection state**: Successfully queried devices marked as Connected
- **Truncated data handling**: Gracefully rejects malformed device data

### 7.2 Integration Tests

Can be added in `tests/integration/` to test with a mock OpenRGB server.

**Not tested (requires hardware):**
- Real OpenRGB server connection
- Multi-device discovery
- Zone enumeration
- Large LED counts

## 8. Future Enhancements (Post-Phase 2)

1. **Zone discovery**: Parse and report individual zones and their LED assignments.
2. **Mode enumeration**: Query and report supported RGB effects per device.
3. **Lighting state readback**: Report current color/brightness/mode (read-only).
4. **Competitive process detection**: Warn if other RGB software is running.
5. **Hardware validation**: Collect field data on real devices for future write capability.
6. **Linux/macOS adapters**: Implement the same protocol for other platforms.

## 9. References

- **OpenRGB SDK**: https://gitlab.com/CalcProgrammer1/OpenRGB/-/wikis/OpenRGB-SDK-(TCP-Socket)
- **Device Model**: `crates/device-model/src/lib.rs`
- **Hardware Core**: `crates/hardware-core/src/device_provider.rs`
- **Adapter Implementation**: `adapters/windows/src/openrgb.rs`

## 10. Limitations & Known Issues

1. **No Linux/macOS implementation**: OpenRGB protocol is TCP-based and cross-platform, but adapters must be validated on target platforms before release.

2. **Empty OpenRGB discovery**: If OpenRGB is running but reports zero devices, this is treated as success (not failure). This is correct behavior; not all devices appear if drivers are missing.

3. **No mode enumeration yet**: The adapter discovers devices and LED counts, but does not parse the mode list. Full mode/effect discovery can be added in Phase 3.

4. **No zone details**: Zones are counted but not individually enumerated. Full zone metadata can be added in Phase 3.

5. **Device ownership**: Does not detect or warn about concurrent RGB software. Ownership detection can be added in Phase 3 if needed.

---

**Next Steps:**  
Phase 3 (future): RGB write capability after protocol validation and hardware testing.
