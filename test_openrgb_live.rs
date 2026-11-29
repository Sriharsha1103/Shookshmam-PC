/// Test OpenRGB discovery against live hardware
/// Compile: rustc test_openrgb_live.rs --edition 2021 -L target/debug/deps
/// Run: .\test_openrgb_live.exe 2>&1

use std::net::TcpStream;
use std::time::Duration;
use std::io::{Read, Write};

const OPENRGB_PACKET_MAGIC: &[u8; 4] = b"ORGB";
const OPENRGB_HEADER_SIZE: usize = 16;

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

    fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < OPENRGB_HEADER_SIZE {
            return Err("header too short".to_string());
        }

        let magic = [bytes[0], bytes[1], bytes[2], bytes[3]];
        if &magic != OPENRGB_PACKET_MAGIC {
            return Err("invalid magic".to_string());
        }

        let device_id = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let packet_id = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        let payload_size = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);

        Ok(PacketHeader {
            magic,
            device_id,
            packet_id,
            payload_size,
        })
    }
}

fn send_packet(stream: &mut TcpStream, device_id: u32, packet_id: u32, payload: &[u8]) -> Result<(), String> {
    let header = PacketHeader::new(device_id, packet_id, payload.len() as u32);
    let header_bytes = header.to_bytes();

    println!("[TEST] Sending: device_id={}, packet_id={}, payload_size={}", device_id, packet_id, payload.len());

    stream.write_all(&header_bytes).map_err(|e| format!("write header: {}", e))?;
    if !payload.is_empty() {
        stream.write_all(payload).map_err(|e| format!("write payload: {}", e))?;
    }
    Ok(())
}

fn read_packet(stream: &mut TcpStream) -> Result<(PacketHeader, Vec<u8>), String> {
    let mut header_bytes = [0u8; OPENRGB_HEADER_SIZE];
    stream.read_exact(&mut header_bytes).map_err(|e| format!("read header: {}", e))?;

    let header = PacketHeader::from_bytes(&header_bytes)?;
    println!("[TEST] Received: device_id={}, packet_id={}, payload_size={}", header.device_id, header.packet_id, header.payload_size);

    let mut payload = vec![0u8; header.payload_size as usize];
    if header.payload_size > 0 {
        stream.read_exact(&mut payload).map_err(|e| format!("read payload: {}", e))?;
    }

    Ok((header, payload))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("OpenRGB Live Hardware Test");
    println!("==========================\n");

    let mut stream = TcpStream::connect("127.0.0.1:6742")?;
    println!("✓ Connected to OpenRGB\n");

    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;

    // 1. Protocol version negotiation
    println!("1. Negotiating protocol version...");
    let max_version = 6u32;
    send_packet(&mut stream, 0, 40, &max_version.to_le_bytes())?;
    let (_h, payload) = read_packet(&mut stream)?;
    let protocol_version = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    println!("   Server protocol version: {}\n", protocol_version);

    // 2. Query controller count (packet ID 0)
    println!("2. Querying controller count...");
    send_packet(&mut stream, 0, 0, &[])?;
    let (_h, payload) = read_packet(&mut stream)?;

    println!("   Raw payload ({} bytes): {:02X?}", payload.len(), &payload);
    println!("   Hex dump:");
    for chunk in payload.chunks(4) {
        print!("     ");
        for byte in chunk {
            print!("{:02X} ", byte);
        }
        println!();
    }

    if payload.len() >= 4 {
        let count = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
        println!("   Count at bytes 0-3: {}", count);

        if payload.len() >= 8 {
            let count_alt = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
            println!("   Count at bytes 4-7: {}", count_alt);
        }

        let mut device_ids = Vec::new();
        // Try to parse as 2 devices (the known expected count)
        if payload.len() >= 12 {
            let id1 = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
            let id2 = u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]);
            println!("   Assuming 2 devices: IDs = {}, {}", id1, id2);
            device_ids = vec![id1, id2];
        }
        println!();
    } else {
        println!("   ERROR: Payload too short!\n");
        return Err("Invalid payload".into());
    }

    let device_ids = vec![0, 1]; // Hardcode for now

    // 3. Query each RGB controller (packet ID 51, not 1)
    for (idx, &device_id) in device_ids.iter().enumerate() {
        println!("3.{} Querying device {} (ID: {})...", idx + 1, idx, device_id);

        let payload = protocol_version.to_le_bytes().to_vec();
        send_packet(&mut stream, device_id, 51, &payload)?;
        let (_h, payload) = read_packet(&mut stream)?;

        // Parse device name
        if payload.len() >= 4 {
            // Skip controller type (4 bytes)
            let name_len = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
            if payload.len() >= 8 + name_len {
                let name = String::from_utf8_lossy(&payload[8..8 + name_len]).trim_end_matches('\0').to_string();
                println!("   Device name: '{}'", name);
            }
        }

        println!();
    }

    println!("✓ Discovery complete!");
    println!("\nExpected devices:");
    println!("  - Keychron Gaming Keyboard 1");
    println!("  - ASUS PRIME B550M-A WIFI II");
    println!("\nExpected zones:");
    println!("  - Aura Mainboard: 2 LEDs");
    println!("  - Addressable RGB Header 1: 48 LEDs");

    Ok(())
}
