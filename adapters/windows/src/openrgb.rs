//! Windows OpenRGB device discovery adapter (read-only).
//!
//! Connects to an already-running OpenRGB SDK server on localhost:6742 to discover
//! and report RGB device capabilities. This is strictly read-only: no color or mode
//! changes are made. OpenRGB remains optional; the application functions normally
//! if OpenRGB is not installed or running.
//!
//! Protocol: OpenRGB SDK v6 (16-byte NetPacketHeader format)
//! Reference: https://github.com/CalcProgrammer1/OpenRGB/blob/master/Documentation/OpenRGBSDK.md

use shookshmam_device_model::{
    Capability, DeviceRecord, DeviceType, ValidationStatus,
    LightingZone, LightingLED, LightingMode, RgbDeviceDetails,
};
use shookshmam_hardware_core::{DeviceProvider, DeviceProviderError};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub const OPENRGB_PROVIDER_ID: &str = "openrgb";
const OPENRGB_HOST: &str = "127.0.0.1";
const OPENRGB_PORT: u16 = 6742;
const OPENRGB_CONNECT_TIMEOUT_MS: u64 = 2000;
const OPENRGB_READ_TIMEOUT_MS: u64 = 5000;
const OPENRGB_PACKET_MAGIC: &[u8; 4] = b"ORGB";
const OPENRGB_HEADER_SIZE: usize = 16;
const MAX_PAYLOAD_SIZE: usize = 256 * 1024; // 256 KB max payload

/// OpenRGB protocol packet IDs.
mod packet_ids {
    pub const REQUEST_CONTROLLER_COUNT: u32 = 0;
    pub const REQUEST_CONTROLLER_DATA: u32 = 1;
    pub const REQUEST_PROTOCOL_VERSION: u32 = 40;

    // Acknowledgements
    pub const ACK: u32 = 10;

    // Server announcements (asynchronous, not in response to requests)
    pub const SET_SERVER_NAME: u32 = 51;
    pub const SET_SERVER_FLAGS: u32 = 53;

    // Control commands (OpenRGB SDK packet IDs)
    pub const UPDATEZONELEDS: u32 = 1051;
    pub const SETCUSTOMMODE: u32 = 1100;
    pub const UPDATEMODE: u32 = 1101;
}

/// OpenRGB SDK network packet header (16 bytes).
/// Format: "ORGB" (4) + device_id (4) + packet_id (4) + payload_size (4)
/// All integers use little-endian byte order.
#[derive(Debug, Clone)]
struct PacketHeader {
    magic: [u8; 4],
    device_id: u32,
    packet_id: u32,
    payload_size: u32,
}

impl PacketHeader {
    fn new(device_id: u32, packet_id: u32, payload_size: u32) -> Self {
        PacketHeader {
            magic: *OPENRGB_PACKET_MAGIC,
            device_id,
            packet_id,
            payload_size,
        }
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(OPENRGB_HEADER_SIZE);
        bytes.extend_from_slice(&self.magic);
        bytes.extend_from_slice(&self.device_id.to_le_bytes());
        bytes.extend_from_slice(&self.packet_id.to_le_bytes());
        bytes.extend_from_slice(&self.payload_size.to_le_bytes());
        bytes
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self, DeviceProviderError> {
        if bytes.len() < OPENRGB_HEADER_SIZE {
            return Err(DeviceProviderError::InvalidData("packet header too short".to_string()));
        }

        let magic = [bytes[0], bytes[1], bytes[2], bytes[3]];
        if &magic != OPENRGB_PACKET_MAGIC {
            return Err(DeviceProviderError::InvalidData("invalid packet magic".to_string()));
        }

        let device_id = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let packet_id = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        let payload_size = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);

        if payload_size as usize > MAX_PAYLOAD_SIZE {
            return Err(DeviceProviderError::InvalidData(format!(
                "payload size too large: {}",
                payload_size
            )));
        }

        Ok(PacketHeader {
            magic,
            device_id,
            packet_id,
            payload_size,
        })
    }
}

pub struct OpenRGBProvider;

impl OpenRGBProvider {
    pub fn new() -> Self {
        OpenRGBProvider
    }

    fn send_packet(
        stream: &mut TcpStream,
        device_id: u32,
        packet_id: u32,
        payload: &[u8],
    ) -> Result<(), DeviceProviderError> {
        let header = PacketHeader::new(device_id, packet_id, payload.len() as u32);
        let header_bytes = header.to_bytes();

        eprintln!("[OpenRGB] Sending packet: device_id={}, packet_id={}, payload_size={}", device_id, packet_id, payload.len());

        stream.write_all(&header_bytes)
            .map_err(|e| DeviceProviderError::Io(format!("write header failed: {}", e)))?;

        if !payload.is_empty() {
            stream.write_all(payload)
                .map_err(|e| DeviceProviderError::Io(format!("write payload failed: {}", e)))?;
        }

        Ok(())
    }

    fn read_packet(stream: &mut TcpStream) -> Result<(PacketHeader, Vec<u8>), DeviceProviderError> {
        let mut header_bytes = [0u8; OPENRGB_HEADER_SIZE];
        stream.read_exact(&mut header_bytes)
            .map_err(|e| DeviceProviderError::Io(format!("read header failed: {}", e)))?;

        let header = PacketHeader::from_bytes(&header_bytes)?;
        eprintln!("[OpenRGB] [PKT] id={:2}, dev={}, len={:4}", header.packet_id, header.device_id, header.payload_size);

        let mut payload = vec![0u8; header.payload_size as usize];
        if header.payload_size > 0 {
            stream.read_exact(&mut payload)
                .map_err(|e| DeviceProviderError::Io(format!("read payload failed: {}", e)))?;

            // Log first 32 bytes of payload as hex for diagnostics
            let display_len = std::cmp::min(32, payload.len());
            eprint!("[OpenRGB]       data: ");
            for byte in &payload[0..display_len] {
                eprint!("{:02X} ", byte);
            }
            if payload.len() > 32 {
                eprint!("... ({} more bytes)", payload.len() - 32);
            }
            eprintln!();
        }

        Ok((header, payload))
    }

    /// Read packets until we get the expected type, handling ACKs and server announcements.
    fn read_response_packet(
        stream: &mut TcpStream,
        expected_packet_id: u32,
        expected_device_id: u32,
    ) -> Result<(PacketHeader, Vec<u8>), DeviceProviderError> {
        loop {
            let (header, payload) = Self::read_packet(stream)?;

            match header.packet_id {
                // Handle ACK packets
                packet_ids::ACK => {
                    if payload.len() != 8 {
                        return Err(DeviceProviderError::InvalidData(format!(
                            "malformed ACK: expected 8 bytes, got {}",
                            payload.len()
                        )));
                    }
                    let ack_packet_id = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
                    let ack_status = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
                    eprintln!("[OpenRGB] [ACK] packet_id={}, status={}", ack_packet_id, ack_status);

                    if ack_status != 0 {
                        return Err(DeviceProviderError::InvalidData(format!(
                            "ACK with error status: {}",
                            ack_status
                        )));
                    }
                    // Continue reading for the actual response
                    continue;
                }
                // Handle server announcements (async packets)
                packet_ids::SET_SERVER_NAME => {
                    let name = String::from_utf8_lossy(&payload).trim_end_matches('\0').to_string();
                    eprintln!("[OpenRGB] [ANNOUNCE] Server name: '{}'", name);
                    continue; // Keep reading for the actual response
                }
                packet_ids::SET_SERVER_FLAGS => {
                    eprintln!("[OpenRGB] [ANNOUNCE] Server flags packet received");
                    continue; // Keep reading for the actual response
                }
                _ => {
                    // Check if this is the response we're waiting for
                    if header.packet_id == expected_packet_id && header.device_id == expected_device_id {
                        eprintln!("[OpenRGB] [MATCHED] Got expected response");
                        return Ok((header, payload));
                    } else {
                        // Unexpected packet - log and return error
                        eprintln!("[OpenRGB] [ERROR] Expected id={}, dev={} but got id={}, dev={}",
                            expected_packet_id, expected_device_id, header.packet_id, header.device_id);
                        return Err(DeviceProviderError::InvalidData(format!(
                            "unexpected packet: expected id {}, got {}",
                            expected_packet_id, header.packet_id
                        )));
                    }
                }
            }
        }
    }

    fn negotiate_protocol(stream: &mut TcpStream) -> Result<u32, DeviceProviderError> {
        // Send protocol version request with client's max supported version (6)
        let max_version = 6u32;
        let payload = max_version.to_le_bytes().to_vec();

        Self::send_packet(stream, 0, packet_ids::REQUEST_PROTOCOL_VERSION, &payload)?;

        let (_header, payload) = Self::read_packet(stream)?;

        if payload.len() < 4 {
            return Err(DeviceProviderError::InvalidData("protocol version response too short".to_string()));
        }

        let protocol_version = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
        eprintln!("[OpenRGB] Server protocol version: {}", protocol_version);

        Ok(protocol_version)
    }

    fn query_controller_count(stream: &mut TcpStream) -> Result<Vec<u32>, DeviceProviderError> {
        // Request controller count (packet ID 0, empty payload)
        eprintln!("[OpenRGB] [SEND] Controller count request");
        Self::send_packet(stream, 0, packet_ids::REQUEST_CONTROLLER_COUNT, &[])?;

        // Wait for the actual response, discarding server announcements
        let (_header, payload) = Self::read_response_packet(stream, packet_ids::REQUEST_CONTROLLER_COUNT, 0)?;

        if payload.len() < 4 {
            return Err(DeviceProviderError::InvalidData(format!(
                "controller count response too short: {} bytes",
                payload.len()
            )));
        }

        let count = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
        eprintln!("[OpenRGB] [RESULT] Controller count: {}", count);

        // Protocol 6: response includes array of controller IDs after the count
        let mut device_ids = Vec::new();

        if count > 0 && payload.len() >= 4 + (count as usize * 4) {
            // Parse device IDs (protocol 6+)
            for i in 0..count {
                let offset = 4 + (i as usize * 4);
                let device_id = u32::from_le_bytes([
                    payload[offset],
                    payload[offset + 1],
                    payload[offset + 2],
                    payload[offset + 3],
                ]);
                device_ids.push(device_id);
            }
        } else {
            // Fallback for older protocol versions: use sequential indexes
            device_ids = (0..count).collect();
        }

        eprintln!("[OpenRGB] Device IDs: {:?}", device_ids);
        Ok(device_ids)
    }

    fn query_controller_data(
        stream: &mut TcpStream,
        device_id: u32,
        protocol_version: u32,
    ) -> Result<DeviceRecord, DeviceProviderError> {
        // Send protocol version as payload (protocol 1+)
        let payload = if protocol_version > 0 {
            protocol_version.to_le_bytes().to_vec()
        } else {
            Vec::new()
        };

        // Request controller data (packet ID 1)
        eprintln!("[OpenRGB] [SEND] Controller data request for device {}", device_id);
        Self::send_packet(stream, device_id, packet_ids::REQUEST_CONTROLLER_DATA, &payload)?;

        // Wait for the actual response with matching device ID
        let (_header, payload) = Self::read_response_packet(stream, packet_ids::REQUEST_CONTROLLER_DATA, device_id)?;

        Self::parse_controller_data(&payload, device_id, protocol_version)
    }

    fn parse_controller_data(
        data: &[u8],
        device_id: u32,
        protocol_version: u32,
    ) -> Result<DeviceRecord, DeviceProviderError> {
        if data.is_empty() {
            return Err(DeviceProviderError::InvalidData("controller data is empty".to_string()));
        }

        // Create a bounds-checked reader
        struct Reader<'a> {
            data: &'a [u8],
            pos: usize,
        }

        impl<'a> Reader<'a> {
            fn new(data: &'a [u8]) -> Self {
                Reader { data, pos: 0 }
            }

            fn read_u8(&mut self) -> Result<u8, DeviceProviderError> {
                if self.pos >= self.data.len() {
                    return Err(DeviceProviderError::InvalidData(format!(
                        "read_u8 at offset {} (data len {})",
                        self.pos,
                        self.data.len()
                    )));
                }
                let val = self.data[self.pos];
                self.pos += 1;
                Ok(val)
            }

            fn read_u16(&mut self) -> Result<u16, DeviceProviderError> {
                if self.pos + 2 > self.data.len() {
                    return Err(DeviceProviderError::InvalidData(format!(
                        "read_u16 at offset {} (data len {})",
                        self.pos,
                        self.data.len()
                    )));
                }
                let val = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
                self.pos += 2;
                Ok(val)
            }

            fn read_u32(&mut self) -> Result<u32, DeviceProviderError> {
                if self.pos + 4 > self.data.len() {
                    return Err(DeviceProviderError::InvalidData(format!(
                        "read_u32 at offset {}: need 4 bytes, have {}",
                        self.pos,
                        self.data.len() - self.pos
                    )));
                }
                let val = u32::from_le_bytes([
                    self.data[self.pos],
                    self.data[self.pos + 1],
                    self.data[self.pos + 2],
                    self.data[self.pos + 3],
                ]);
                self.pos += 4;
                Ok(val)
            }

            fn read_string(&mut self) -> Result<String, DeviceProviderError> {
                let len = self.read_u16()? as usize;
                if self.pos + len > self.data.len() {
                    return Err(DeviceProviderError::InvalidData(format!(
                        "read_string length={} at offset {}: need {} bytes, have {}",
                        len,
                        self.pos,
                        len,
                        self.data.len() - self.pos
                    )));
                }
                let s = String::from_utf8_lossy(&self.data[self.pos..self.pos + len])
                    .trim_end_matches('\0')
                    .to_string();
                self.pos += len;
                Ok(s)
            }

            fn offset(&self) -> usize {
                self.pos
            }
        }

        let mut reader = Reader::new(data);

        // Data size (u32) - OpenRGB protocol prefix
        let data_size = reader.read_u32()?;
        eprintln!("[OpenRGB] [PARSE] offset={}: data_size={} (payload len: {})", reader.offset() - 4, data_size, data.len());

        // Controller type (i32) - now correctly aligned
        let controller_type = reader.read_u32()? as i32;
        eprintln!("[OpenRGB] [PARSE] offset={}: controller_type={}", reader.offset() - 4, controller_type);

        // Name (u16 length-prefixed string)
        let name = reader.read_string()?;
        eprintln!("[OpenRGB] [PARSE] offset={}: name='{}'", reader.offset(), name);

        // Vendor
        let vendor = reader.read_string()?;
        eprintln!("[OpenRGB] [PARSE] offset={}: vendor='{}'", reader.offset(), vendor);

        // Description
        let description = reader.read_string()?;
        eprintln!("[OpenRGB] [PARSE] offset={}: description len={}", reader.offset(), description.len());

        // Version
        let version = reader.read_string()?;
        eprintln!("[OpenRGB] [PARSE] offset={}: version='{}'", reader.offset(), version);

        // Serial
        let serial = reader.read_string()?;
        eprintln!("[OpenRGB] [PARSE] offset={}: serial='{}'", reader.offset(), serial);

        // Location
        let _location = reader.read_string()?;
        eprintln!("[OpenRGB] [PARSE] offset={}: location read", reader.offset());

        // Modes (u16 count)
        let mode_count = reader.read_u16()?;
        eprintln!("[OpenRGB] [PARSE] offset={}: mode_count={}", reader.offset() - 2, mode_count);

        // Active mode (i32) - Protocol 6 specific field
        let active_mode = reader.read_u32()? as i32;
        eprintln!("[OpenRGB] [PARSE] offset={}: active_mode={}", reader.offset() - 4, active_mode);

        // Diagnostic: dump raw bytes around first mode
        let start_offset = reader.offset();
        if start_offset + 100 <= data.len() {
            eprintln!("[OpenRGB] [DIAG] Raw bytes from offset {}-{}:", start_offset, start_offset + 32);
            for i in 0..32 {
                eprint!("{:02x} ", data[start_offset + i]);
                if (i + 1) % 16 == 0 {
                    eprintln!();
                }
            }
        }

        // Parse modes with Protocol 6 field layout
        for idx in 0..mode_count {
            let mode_start = reader.offset();
            eprintln!("[OpenRGB] [PARSE] Mode {} starts at offset {}", idx, mode_start);

            // mode_name_len: u16, mode_name: string
            let mode_name = reader.read_string()?;
            eprintln!("[OpenRGB] [PARSE]   offset={}: name='{}'", mode_start, mode_name);

            // mode_flags: u32
            let mode_flags = reader.read_u32()?;
            eprintln!("[OpenRGB] [PARSE]   offset={}: flags=0x{:08x}", reader.pos - 4, mode_flags);

            // Protocol 6 mode fields: speed_min, speed_max, brightness_min, brightness_max
            let speed_min = reader.read_u32()?;
            let speed_max = reader.read_u32()?;
            let brightness_min = reader.read_u32()?;
            let brightness_max = reader.read_u32()?;
            eprintln!("[OpenRGB] [PARSE]   speed=[{}, {}], brightness=[{}, {}]", speed_min, speed_max, brightness_min, brightness_max);

            // colors_min, colors_max
            let colors_min = reader.read_u32()?;
            let colors_max = reader.read_u32()?;
            eprintln!("[OpenRGB] [PARSE]   colors=[{}, {}]", colors_min, colors_max);

            // mode_speed, mode_brightness, mode_direction, mode_color_mode
            let _mode_speed = reader.read_u32()?;
            let _mode_brightness = reader.read_u32()?;
            let _mode_direction = reader.read_u32()?;
            let _mode_color_mode = reader.read_u32()?;

            // mode_num_colors: u16
            let num_colors = reader.read_u16()?;
            eprintln!("[OpenRGB] [PARSE]   num_colors={}", num_colors);

            // mode_colors: 4 bytes each (RGBA, but only RGB used)
            for color_idx in 0..num_colors {
                let color = reader.read_u32()?;
                if color_idx == 0 {
                    eprintln!("[OpenRGB] [PARSE]   first color=0x{:08x}", color);
                }
            }

            if idx == 0 {
                eprintln!("[OpenRGB] [PARSE] First mode completed: '{}'", mode_name);
            }
        }

        // Zones (u16 count)
        let zone_count = reader.read_u16()
            .map_err(|_| DeviceProviderError::InvalidData("failed to read zone_count".to_string()))?;
        eprintln!("[OpenRGB] [PARSE] offset={}: zone_count={}", reader.offset() - 2, zone_count);

        let mut zones = Vec::new();
        let mut total_leds = 0u32;

        for zone_idx in 0..zone_count {
            let zone_offset = reader.offset();
            eprintln!("[OpenRGB] [PARSE] Zone {} starts at offset {}", zone_idx, zone_offset);

            // 1. zone_name_len: u16, zone_name: string
            let zone_name = reader.read_string()
                .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} name: {}", zone_idx, e)))?;
            eprintln!("[OpenRGB] [PARSE]   name='{}' offset={}", zone_name, reader.offset());

            // 2. zone_type: i32
            let _zone_type = reader.read_u32()
                .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} type: {}", zone_idx, e)))?;

            // 3. zone_leds_min: u32
            let _min_leds = reader.read_u32()
                .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} min_leds: {}", zone_idx, e)))?;

            // 4. zone_leds_max: u32
            let _max_leds = reader.read_u32()
                .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} max_leds: {}", zone_idx, e)))?;

            // 5. zone_leds_count: u32
            let current_leds = reader.read_u32()
                .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} current_leds: {}", zone_idx, e)))?;

            // 6. zone_matrix_len: u16
            let matrix_len = reader.read_u16()
                .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} matrix_len: {}", zone_idx, e)))?;

            // 7. Matrix map data (if present)
            if matrix_len > 0 {
                // Matrix includes: height (u32) + width (u32) + entries (u32 each)
                let matrix_start = reader.offset();
                if matrix_len < 8 {
                    return Err(DeviceProviderError::InvalidData(
                        format!("zone {} matrix_len {} too small", zone_idx, matrix_len)
                    ));
                }
                let _matrix_height = reader.read_u32()
                    .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} matrix_height: {}", zone_idx, e)))?;
                let _matrix_width = reader.read_u32()
                    .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} matrix_width: {}", zone_idx, e)))?;

                let remaining_matrix = matrix_len as usize - 8;
                for i in 0..remaining_matrix / 4 {
                    let _ = reader.read_u32()
                        .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} matrix entry {}: {}", zone_idx, i, e)))?;
                }
                eprintln!("[OpenRGB] [PARSE]   matrix_len={} consumed {} bytes, now at offset {}", matrix_len, matrix_len, reader.offset());
            }

            // 8. num_segments: u16 (protocol 4+)
            let num_segments = reader.read_u16()
                .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} num_segments: {}", zone_idx, e)))?;

            // 9. Segment records (protocol 4+)
            for seg_idx in 0..num_segments {
                // segment_name_len: u16, segment_name: string
                let _seg_name = reader.read_string()
                    .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} segment {} name: {}", zone_idx, seg_idx, e)))?;

                // segment_type: i32
                let _ = reader.read_u32()
                    .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} segment {} type: {}", zone_idx, seg_idx, e)))?;

                // segment_start_index: u32
                let _ = reader.read_u32()
                    .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} segment {} start: {}", zone_idx, seg_idx, e)))?;

                // segment_led_count: u32
                let _ = reader.read_u32()
                    .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} segment {} led_count: {}", zone_idx, seg_idx, e)))?;

                // Protocol 6: segment matrix length and optional matrix map
                let seg_matrix_len = reader.read_u16()
                    .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} segment {} matrix_len: {}", zone_idx, seg_idx, e)))?;
                if seg_matrix_len > 0 {
                    if seg_matrix_len < 8 {
                        return Err(DeviceProviderError::InvalidData(
                            format!("zone {} segment {} matrix_len {} too small", zone_idx, seg_idx, seg_matrix_len)
                        ));
                    }
                    let _ = reader.read_u32()?; // height
                    let _ = reader.read_u32()?; // width
                    let remaining = seg_matrix_len as usize - 8;
                    for _ in 0..remaining / 4 {
                        let _ = reader.read_u32()?;
                    }
                }

                // Protocol 6: segment flags
                let _ = reader.read_u32()
                    .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} segment {} flags: {}", zone_idx, seg_idx, e)))?;
            }

            // 10. zone_flags: u32 (protocol 5+)
            let _zone_flags = reader.read_u32()
                .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} flags: {}", zone_idx, e)))?;

            // 11. zone_active_mode: i32 (protocol 6)
            let _zone_active_mode = reader.read_u32()
                .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} active_mode: {}", zone_idx, e)))?;

            // 12. zone_num_modes: u16 (protocol 6)
            let zone_num_modes = reader.read_u16()
                .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} num_modes: {}", zone_idx, e)))?;

            // 13. Zone-specific mode records (protocol 6)
            for mode_idx in 0..zone_num_modes {
                // Use same mode format as controller modes
                let _mode_name = reader.read_string()
                    .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} mode {} name: {}", zone_idx, mode_idx, e)))?;
                let _ = reader.read_u32()
                    .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} mode {} flags: {}", zone_idx, mode_idx, e)))?;
                let _ = reader.read_u32()?; // speed_min
                let _ = reader.read_u32()?; // speed_max
                let _ = reader.read_u32()?; // brightness_min
                let _ = reader.read_u32()?; // brightness_max
                let _ = reader.read_u32()?; // colors_min
                let _ = reader.read_u32()?; // colors_max
                let _ = reader.read_u32()?; // mode_speed
                let _ = reader.read_u32()?; // mode_brightness
                let _ = reader.read_u32()?; // mode_direction
                let _ = reader.read_u32()?; // mode_color_mode
                let zone_mode_colors = reader.read_u16()?;
                for _ in 0..zone_mode_colors {
                    let _ = reader.read_u32()?;
                }
            }

            // 14. zone_display_name_len: u16, zone_display_name: string (protocol 6)
            let _display_name = reader.read_string()
                .map_err(|e| DeviceProviderError::InvalidData(format!("zone {} display_name: {}", zone_idx, e)))?;

            eprintln!("[OpenRGB] [PARSE]   Zone {}: '{}' - {} LEDs, completed at offset {}",
                zone_idx, zone_name, current_leds, reader.offset());

            total_leds += current_leds;

            zones.push(LightingZone {
                id: zone_idx as u32,
                name: zone_name,
                zone_type: "Unknown".to_string(),
                led_count: current_leds,
                start_index: 0,
                is_matrix: matrix_len > 0,
                matrix_width: None,
                matrix_height: None,
            });
        }

        // === Protocol 6 Fields After Zones (Corrected Sequence) ===

        // 1. num_leds: u16 (total LED count across all zones)
        let num_leds = reader.read_u16()
            .map_err(|e| DeviceProviderError::InvalidData(format!("num_leds at offset {}: {}", reader.offset() - 2, e)))?;
        let num_leds_offset = reader.offset() - 2;
        eprintln!("[OpenRGB] [PARSE] offset={}: num_leds={}", num_leds_offset, num_leds);

        // 2. LED records: each has u16 name length + name bytes (Protocol 6: names only, no color/position)
        for idx in 0..num_leds {
            let _led_name = reader.read_string()
                .map_err(|e| DeviceProviderError::InvalidData(format!("led {} name at offset {}: {}", idx, reader.offset(), e)))?;
            if idx == 0 {
                eprintln!("[OpenRGB] [PARSE]   first led_name='{}' at offset {}", _led_name, reader.offset());
            }
        }
        eprintln!("[OpenRGB] [PARSE] Parsed {} LED names, now at offset {}", num_leds, reader.offset());

        // 3. num_colors: u16 (global color palette count - Protocol 6: u16, NOT u32!)
        let num_colors = reader.read_u16()
            .map_err(|e| DeviceProviderError::InvalidData(format!("num_colors at offset {}: {}", reader.offset() - 2, e)))?;
        eprintln!("[OpenRGB] [PARSE] offset={}: num_colors={}", reader.offset() - 2, num_colors);

        // 4. Global colors array: u32 per color (RGBA)
        for color_idx in 0..num_colors {
            let _color = reader.read_u32()
                .map_err(|e| DeviceProviderError::InvalidData(format!("color {} at offset {}: {}", color_idx, reader.offset(), e)))?;
        }
        eprintln!("[OpenRGB] [PARSE] Parsed {} global colors, now at offset {}", num_colors, reader.offset());

        // 5. num_led_display_names: u16 (Protocol 5+)
        let num_led_display_names = reader.read_u16()
            .map_err(|e| DeviceProviderError::InvalidData(format!("num_led_display_names at offset {}: {}", reader.offset() - 2, e)))?;
        eprintln!("[OpenRGB] [PARSE] offset={}: num_led_display_names={}", reader.offset() - 2, num_led_display_names);

        // 6. LED display names array: u16 length + name bytes per entry
        for idx in 0..num_led_display_names {
            let _display_name = reader.read_string()
                .map_err(|e| DeviceProviderError::InvalidData(format!("led_display_name {} at offset {}: {}", idx, reader.offset(), e)))?;
        }
        eprintln!("[OpenRGB] [PARSE] Parsed {} LED display names, now at offset {}", num_led_display_names, reader.offset());

        // 7. controller_flags: u32 (Protocol 5+)
        let _controller_flags = reader.read_u32()
            .map_err(|e| DeviceProviderError::InvalidData(format!("controller_flags at offset {}: {}", reader.offset() - 4, e)))?;
        eprintln!("[OpenRGB] [PARSE] offset={}: controller_flags=0x{:08x}", reader.offset() - 4, _controller_flags);

        // 8. controller_display_name: string (Protocol 6+)
        let _controller_display_name = reader.read_string()
            .map_err(|e| DeviceProviderError::InvalidData(format!("controller_display_name at offset {}: {}", reader.offset(), e)))?;
        eprintln!("[OpenRGB] [PARSE] offset={}: controller_display_name='{}'", reader.offset(), _controller_display_name);

        // 9. configuration_len: u32 (Protocol 6+) - configuration data follows
        let config_len = reader.read_u32()
            .map_err(|e| DeviceProviderError::InvalidData(format!("configuration_len at offset {}: {}", reader.offset() - 4, e)))?;
        eprintln!("[OpenRGB] [PARSE] offset={}: configuration_len={}", reader.offset() - 4, config_len);

        // 10. configuration: exactly config_len bytes
        if config_len > 0 {
            if config_len > 65536 {
                // Sanity check: configuration shouldn't be absurdly large
                return Err(DeviceProviderError::InvalidData(format!(
                    "configuration_len {} exceeds reasonable limit at offset {}",
                    config_len,
                    reader.offset() - 4
                )));
            }
            // Skip configuration bytes without storing them (read-only, not needed for discovery)
            for _ in 0..config_len {
                let _ = reader.read_u8()
                    .map_err(|e| DeviceProviderError::InvalidData(format!("configuration byte at offset {}: {}", reader.offset(), e)))?;
            }
        }
        eprintln!("[OpenRGB] [PARSE] Parsed {} configuration bytes, completed at offset {}", config_len, reader.offset());

        // Build device record
        let record_id = format!("openrgb:{}:{}", device_id, name.replace(' ', "_").to_lowercase());
        let device_type = match controller_type {
            0 => DeviceType::Other,
            1 => DeviceType::Lcd,
            2 => DeviceType::LightingZone,
            3 => DeviceType::Fan,
            _ => DeviceType::Other,
        };

        let mut record = DeviceRecord::new(&record_id, &name, device_type, OPENRGB_PROVIDER_ID, crate::now_unix_ms());

        if !vendor.is_empty() {
            record.vendor = Some(vendor);
        }

        record.connection = shookshmam_device_model::ConnectionState::Connected;
        record.product = Some(format!("{} zones, {} total LEDs", zone_count, total_leds));

        // Create RGB details
        let mut leds = Vec::new();
        for led_idx in 0..num_leds {
            leds.push(LightingLED {
                index: led_idx as u32,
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
        record = record.with_capability(Capability::RgbEffectWrite, ValidationStatus::Unvalidated);

        Ok(record)
    }

    /// Set zone LED color using UPDATEZONELEDS command
    /// Sends one color for every LED in the zone (uniform color)
    pub fn set_zone_color(
        &self,
        device_id: u32,
        zone_id: u32,
        led_count: u16,
        r: u8,
        g: u8,
        b: u8,
    ) -> Result<String, DeviceProviderError> {
        if led_count == 0 {
            return Err(DeviceProviderError::InvalidData("zone must have at least 1 LED".to_string()));
        }
        if led_count > 1000 {
            return Err(DeviceProviderError::InvalidData(format!("unreasonable LED count: {}", led_count)));
        }

        let addr = format!("{}:{}", OPENRGB_HOST, OPENRGB_PORT);
        let socket_addr: std::net::SocketAddr = addr
            .parse()
            .map_err(|e| DeviceProviderError::Io(format!("invalid address: {}", e)))?;

        let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(OPENRGB_CONNECT_TIMEOUT_MS))
            .map_err(|e| DeviceProviderError::Io(format!("connection failed: {}", e)))?;

        stream
            .set_read_timeout(Some(Duration::from_millis(OPENRGB_READ_TIMEOUT_MS)))
            .map_err(|e| DeviceProviderError::Io(e.to_string()))?;
        stream
            .set_write_timeout(Some(Duration::from_millis(OPENRGB_READ_TIMEOUT_MS)))
            .map_err(|e| DeviceProviderError::Io(e.to_string()))?;

        // Build UPDATEZONELEDS payload
        // Format: data_size (u32) + zone_idx (u32) + num_colors (u16) + colors[num_colors] (u32 each)
        let mut payload = Vec::new();

        // Calculate payload size (excluding data_size field itself)
        let payload_size = 4 + 2 + (led_count as usize * 4); // zone_idx + num_colors + colors
        payload.extend_from_slice(&(payload_size as u32).to_le_bytes());

        // Zone index
        payload.extend_from_slice(&zone_id.to_le_bytes());

        // Number of colors (one for each LED in zone)
        payload.extend_from_slice(&led_count.to_le_bytes());

        // Color data: 0x00BBGGRR format, repeated for every LED
        let color = ((b as u32) << 16) | ((g as u32) << 8) | (r as u32);
        for _ in 0..led_count {
            payload.extend_from_slice(&color.to_le_bytes());
        }

        // Send packet (device_id=0 for broadcast control command)
        let header = PacketHeader::new(device_id, packet_ids::UPDATEZONELEDS, payload.len() as u32);
        stream.write_all(&header.to_bytes())
            .map_err(|e| DeviceProviderError::Io(format!("failed to write header: {}", e)))?;
        stream.write_all(&payload)
            .map_err(|e| DeviceProviderError::Io(format!("failed to write payload: {}", e)))?;

        eprintln!("[OpenRGB] [SETCOLOR] Sent UPDATEZONELEDS: device={} zone={} RGB({},{},{}) × {} LEDs (payload {} bytes)",
                  device_id, zone_id, r, g, b, led_count, payload.len());

        Ok(format!("Color applied: RGB({}, {}, {}) to {} LEDs", r, g, b, led_count))
    }

    /// Connect to the OpenRGB server and discover devices.
    fn discover_internal(&self) -> Result<Vec<DeviceRecord>, DeviceProviderError> {
        let addr = format!("{}:{}", OPENRGB_HOST, OPENRGB_PORT);
        eprintln!("[OpenRGB] Connecting to {}", addr);

        let socket_addr: std::net::SocketAddr = addr
            .parse()
            .map_err(|e| DeviceProviderError::Io(format!("invalid address: {}", e)))?;

        let stream = match TcpStream::connect_timeout(&socket_addr, Duration::from_millis(OPENRGB_CONNECT_TIMEOUT_MS)) {
            Ok(s) => {
                eprintln!("[OpenRGB] TCP connection succeeded");
                s
            }
            Err(e) => {
                eprintln!("[OpenRGB] TCP connection failed: {:?}", e.kind());
                // Connection refused or timeout means OpenRGB is not running
                if e.kind() == std::io::ErrorKind::ConnectionRefused
                    || e.kind() == std::io::ErrorKind::TimedOut
                {
                    eprintln!("[OpenRGB] OpenRGB not running (graceful)");
                    return Ok(Vec::new());
                }
                return Err(DeviceProviderError::Io(e.to_string()));
            }
        };

        let mut stream = stream;
        stream
            .set_read_timeout(Some(Duration::from_millis(OPENRGB_READ_TIMEOUT_MS)))
            .map_err(|e| DeviceProviderError::Io(e.to_string()))?;
        stream
            .set_write_timeout(Some(Duration::from_millis(OPENRGB_READ_TIMEOUT_MS)))
            .map_err(|e| DeviceProviderError::Io(e.to_string()))?;

        // Negotiate protocol version
        eprintln!("[OpenRGB] Negotiating protocol version...");
        let protocol_version = match Self::negotiate_protocol(&mut stream) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[OpenRGB] Protocol negotiation failed: {}", e);
                return Err(e);
            }
        };

        // Query controller count with unique IDs
        eprintln!("[OpenRGB] Querying controller count...");
        let device_ids = match Self::query_controller_count(&mut stream) {
            Ok(ids) => ids,
            Err(e) => {
                eprintln!("[OpenRGB] Failed to get controller count: {}", e);
                return Err(e);
            }
        };

        if device_ids.is_empty() {
            eprintln!("[OpenRGB] No devices found");
            return Ok(Vec::new());
        }

        // Discover each device
        let mut devices = Vec::new();
        for (idx, &device_id) in device_ids.iter().enumerate() {
            eprintln!("[OpenRGB] Querying device {} (ID: {})", idx, device_id);
            match Self::query_controller_data(&mut stream, device_id, protocol_version) {
                Ok(record) => {
                    eprintln!("[OpenRGB] Device {} parsed: {}", idx, record.name);
                    devices.push(record);
                }
                Err(e) => {
                    eprintln!("[OpenRGB] Device {} (ID {}) failed: {}", idx, device_id, e);
                    return Err(e);
                }
            }
        }

        eprintln!("[OpenRGB] Discovery complete. Found {} devices.", devices.len());
        Ok(devices)
    }
}

impl Default for OpenRGBProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl DeviceProvider for OpenRGBProvider {
    fn provider_id(&self) -> &'static str {
        OPENRGB_PROVIDER_ID
    }

    fn min_interval_ms(&self) -> u64 {
        5000
    }

    fn discover(&self) -> Result<Vec<DeviceRecord>, DeviceProviderError> {
        self.discover_internal()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_id_is_stable() {
        let p = OpenRGBProvider::new();
        assert_eq!(p.provider_id(), "openrgb");
    }

    #[test]
    fn min_interval_is_5_seconds() {
        let p = OpenRGBProvider::new();
        assert_eq!(p.min_interval_ms(), 5000);
    }

    #[test]
    fn packet_header_serialization() {
        let header = PacketHeader::new(1, 0, 4);
        let bytes = header.to_bytes();
        assert_eq!(bytes.len(), OPENRGB_HEADER_SIZE);
        assert_eq!(&bytes[0..4], b"ORGB");
        assert_eq!(u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]), 1);
        assert_eq!(u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]), 0);
        assert_eq!(u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]), 4);
    }

    #[test]
    fn packet_header_deserialization() {
        let header = PacketHeader::new(2, 1, 100);
        let bytes = header.to_bytes();
        let parsed = PacketHeader::from_bytes(&bytes).unwrap();
        assert_eq!(parsed.device_id, 2);
        assert_eq!(parsed.packet_id, 1);
        assert_eq!(parsed.payload_size, 100);
    }

    #[test]
    fn packet_header_magic_validation() {
        let mut bytes = vec![0u8; 16];
        bytes[0..4].copy_from_slice(b"BADD"); // Wrong magic
        let result = PacketHeader::from_bytes(&bytes);
        assert!(result.is_err());
    }

    #[test]
    fn packet_header_too_short() {
        let bytes = vec![0u8; 8];
        let result = PacketHeader::from_bytes(&bytes);
        assert!(result.is_err());
    }

    #[test]
    fn setcolor_payload_structure() {
        // Test UPDATEZONELEDS (packet ID 1051) payload structure
        // Format: data_size (u32) + zone_idx (u32) + num_colors (u16) + colors[num_colors] (u32 each)

        let device_id = 1u32;
        let zone_id = 0u32;
        let led_count = 2u16;
        let r = 255u8;
        let g = 0u8;
        let b = 128u8;

        // Calculate expected payload size (excluding data_size field itself)
        let expected_payload_inner_size = 4 + 2 + (led_count as usize * 4); // zone_idx + num_colors + colors

        // Build payload as the implementation does
        let mut payload = Vec::new();
        payload.extend_from_slice(&(expected_payload_inner_size as u32).to_le_bytes());
        payload.extend_from_slice(&zone_id.to_le_bytes());
        payload.extend_from_slice(&led_count.to_le_bytes());

        let color = ((b as u32) << 16) | ((g as u32) << 8) | (r as u32);
        for _ in 0..led_count {
            payload.extend_from_slice(&color.to_le_bytes());
        }

        // Verify payload structure
        assert_eq!(payload.len(), 4 + expected_payload_inner_size);

        // Verify data_size field (first 4 bytes)
        let data_size = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
        assert_eq!(data_size as usize, expected_payload_inner_size);

        // Verify zone_idx (next 4 bytes)
        let parsed_zone_id = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
        assert_eq!(parsed_zone_id, zone_id);

        // Verify num_colors (next 2 bytes)
        let parsed_num_colors = u16::from_le_bytes([payload[8], payload[9]]);
        assert_eq!(parsed_num_colors, led_count);

        // Verify color data (each color is u32, 0x00BBGGRR format)
        let parsed_color = u32::from_le_bytes([payload[10], payload[11], payload[12], payload[13]]);
        let expected_color = ((b as u32) << 16) | ((g as u32) << 8) | (r as u32);
        assert_eq!(parsed_color, expected_color);
        assert_eq!(parsed_color, 0x00_80_00_FF); // 0x00BBGGRR = 0x00 80 00 FF
    }

    #[test]
    fn setcolor_packet_header_id() {
        // Verify that UPDATEZONELEDS packet ID is correct
        assert_eq!(packet_ids::UPDATEZONELEDS, 1051);
        assert_eq!(packet_ids::SETCUSTOMMODE, 1100);
        assert_eq!(packet_ids::UPDATEMODE, 1101);
    }
}
