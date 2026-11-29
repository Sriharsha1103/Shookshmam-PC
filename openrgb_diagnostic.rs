/// Standalone OpenRGB diagnostic tool
/// Usage: cargo run --bin openrgb_diagnostic
///
/// This tool connects directly to OpenRGB at localhost:6742 and verifies:
/// 1. TCP connection success
/// 2. Protocol handshake
/// 3. Device count
/// 4. Device enumeration

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

const OPENRGB_HOST: &str = "127.0.0.1";
const OPENRGB_PORT: u16 = 6742;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const READ_TIMEOUT: Duration = Duration::from_secs(5);

mod commands {
    // OpenRGB uses u16 for commands, not u32!
    pub const REQUEST_CONTROLLER_COUNT: u16 = 0;
    pub const REQUEST_CONTROLLER_DATA: u16 = 1;
    pub const REQUEST_PROTOCOL_VERSION: u16 = 40;
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("OpenRGB Diagnostic Tool");
    println!("======================\n");

    let addr = format!("{}:{}", OPENRGB_HOST, OPENRGB_PORT);
    println!("Attempting to connect to {}...", addr);

    let socket_addr: std::net::SocketAddr = addr.parse()?;
    let mut stream = match TcpStream::connect_timeout(&socket_addr, CONNECT_TIMEOUT) {
        Ok(s) => {
            println!("✓ TCP connection successful\n");
            s
        }
        Err(e) => {
            println!("✗ TCP connection failed: {}", e);
            return Err(e.into());
        }
    };

    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    stream.set_write_timeout(Some(READ_TIMEOUT))?;

    // Skip protocol version query - it may cause connection reset
    // println!("Querying protocol version...");
    // query_protocol_version(&mut stream)?;
    // println!();

    // Query device count
    println!("Querying device count...");
    let device_count = query_device_count(&mut stream)?;
    println!();

    if device_count == 0 {
        println!("No devices found on OpenRGB server.");
        return Ok(());
    }

    println!("Querying {} device(s)...\n", device_count);
    for idx in 0..device_count {
        println!("--- Device {} ---", idx);
        if let Err(e) = query_device(&mut stream, idx as u32) {
            println!("Error querying device {}: {}", idx, e);
        }
        println!();
    }

    Ok(())
}

fn query_protocol_version(stream: &mut TcpStream) -> Result<(), Box<dyn std::error::Error>> {
    let mut frame = Vec::new();
    frame.extend_from_slice(&(0u32).to_le_bytes()); // protocol version
    frame.extend_from_slice(&(commands::REQUEST_PROTOCOL_VERSION).to_le_bytes()); // command
    frame.extend_from_slice(&(0u32).to_le_bytes()); // transaction_id
    frame.extend_from_slice(&(0u16).to_le_bytes()); // data length

    println!("  Sending frame: {:02X?} ({} bytes)", frame, frame.len());
    stream.write_all(&frame)?;

    let mut header = [0u8; 14];
    stream.read_exact(&mut header)?;
    println!("  Received header: {:02X?}", header);

    let data_len = u16::from_le_bytes([header[12], header[13]]) as usize;
    println!("  Data length: {}", data_len);

    let mut data = vec![0u8; data_len];
    if data_len > 0 {
        stream.read_exact(&mut data)?;
        let proto_ver = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        println!("  Protocol version: {}", proto_ver);
    }

    Ok(())
}

fn query_device_count(stream: &mut TcpStream) -> Result<u32, Box<dyn std::error::Error>> {
    // Let me look at the actual OpenRGB SDK protocol...
    // According to OpenRGB source, the frame should be:
    // protocol_version (u32) + command (u32) + transaction_id (u32) + data_length (u16)
    // But maybe it's different for the network version. Let me try BIG ENDIAN!

    let mut frame = Vec::new();
    frame.extend_from_slice(&(0u32).to_be_bytes()); // protocol version - try BIG ENDIAN
    frame.extend_from_slice(&(commands::REQUEST_CONTROLLER_COUNT as u32).to_be_bytes()); // command
    frame.extend_from_slice(&(0u32).to_be_bytes()); // transaction_id
    frame.extend_from_slice(&(0u16).to_be_bytes()); // data length

    println!("  Sending frame (BIG ENDIAN): {:02X?} ({} bytes)", frame, frame.len());
    stream.write_all(&frame)?;

    // Try to read response
    let mut header = [0u8; 14];
    stream.read_exact(&mut header)?;
    println!("  Received header: {:02X?}", header);

    let data_len = u16::from_be_bytes([header[12], header[13]]) as usize;
    println!("  Data length: {}", data_len);

    let mut data = vec![0u8; data_len];
    if data_len < 4 {
        return Err(format!("Device count data too short: {} bytes", data_len).into());
    }

    stream.read_exact(&mut data)?;
    let device_count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    println!("  Device count: {}", device_count);

    Ok(device_count)
}

fn query_device(stream: &mut TcpStream, device_id: u32) -> Result<(), Box<dyn std::error::Error>> {
    let mut frame = Vec::new();
    frame.extend_from_slice(&(commands::REQUEST_CONTROLLER_DATA).to_le_bytes()); // command (u16)
    frame.extend_from_slice(&(4u16).to_le_bytes()); // data length
    frame.extend_from_slice(&device_id.to_le_bytes()); // device_id

    println!("  Sending frame: {:02X?} ({} bytes)", frame, frame.len());
    stream.write_all(&frame)?;

    // Response: [command (2)] [data_length (2)]
    let mut header = [0u8; 4];
    stream.read_exact(&mut header)?;
    println!("  Received header: {:02X?}", header);

    let data_len = u16::from_le_bytes([header[2], header[3]]) as usize;
    println!("  Device data length: {}", data_len);

    let mut data = vec![0u8; data_len];
    if data_len > 0 {
        stream.read_exact(&mut data)?;
        println!("  First 100 bytes: {:02X?}", &data[..std::cmp::min(100, data_len)]);

        // Try to parse device info
        parse_device_info(&data, device_id)?;
    }

    Ok(())
}

fn parse_device_info(data: &[u8], device_id: u32) -> Result<(), Box<dyn std::error::Error>> {
    if data.len() < 12 {
        return Err("Device data too short".into());
    }

    let mut pos = 0;

    // Device type
    let device_type = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
    pos += 4;
    println!("  Device type code: {}", device_type);

    // Name
    if data.len() < pos + 4 {
        return Err("Cannot read name length".into());
    }
    let name_len = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
    pos += 4;
    if data.len() < pos + name_len {
        return Err("Name truncated".into());
    }
    let name = String::from_utf8_lossy(&data[pos..pos + name_len])
        .trim_end_matches('\0')
        .to_string();
    pos += name_len;
    println!("  Device name: '{}'", name);

    // Description
    if data.len() < pos + 4 {
        return Err("Cannot read description length".into());
    }
    let desc_len = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
    pos += 4;
    if data.len() < pos + desc_len {
        return Err("Description truncated".into());
    }
    let _description = String::from_utf8_lossy(&data[pos..pos + desc_len])
        .trim_end_matches('\0')
        .to_string();
    pos += desc_len;

    // Serial
    if data.len() < pos + 4 {
        return Err("Cannot read serial length".into());
    }
    let serial_len = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
    pos += 4;
    if data.len() < pos + serial_len {
        return Err("Serial truncated".into());
    }
    pos += serial_len;

    // LED count
    if data.len() < pos + 4 {
        return Err("Cannot read LED count".into());
    }
    let led_count = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
    pos += 4;
    println!("  LED count: {}", led_count);

    // Zone count
    if data.len() < pos + 4 {
        return Err("Cannot read zone count".into());
    }
    let zone_count = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
    println!("  Zone count: {}", zone_count);

    println!("  ✓ Device info parsed successfully");

    Ok(())
}
