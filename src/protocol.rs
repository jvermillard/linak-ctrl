//! LINAK DPG over BLE — encoding/decoding only, no I/O.
//! Reference: https://github.com/sandro-salzmann/better-desk-control/blob/main/docs/protocol.md

use uuid::{Uuid, uuid};

pub const SERVICE: Uuid = uuid!("99fa0001-338a-1024-8a49-009c0215f78a");
/// Direct UP/DOWN/STOP (write).
pub const CONTROL: Uuid = uuid!("99fa0002-338a-1024-8a49-009c0215f78a");
/// Error / feedback (notify).
pub const ERROR: Uuid = uuid!("99fa0003-338a-1024-8a49-009c0215f78a");
/// DPG info / presets (write + notify).
pub const DPG: Uuid = uuid!("99fa0011-338a-1024-8a49-009c0215f78a");
/// Height + speed (read + notify).
pub const HEIGHT: Uuid = uuid!("99fa0021-338a-1024-8a49-009c0215f78a");

pub const CMD_UP: [u8; 2] = [0x47, 0x00];
pub const CMD_DOWN: [u8; 2] = [0x46, 0x00];
pub const CMD_STOP: [u8; 2] = [0xff, 0x00];
pub const CMD_RELEASE: [u8; 2] = [0x01, 0x80];

/// Number of memory slots exposed by the desk.
pub const PRESET_SLOTS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
}

impl Direction {
    pub fn command(self) -> [u8; 2] {
        match self {
            Direction::Up => CMD_UP,
            Direction::Down => CMD_DOWN,
        }
    }
}

/// Height in raw counts (0.1 mm above the desk's lowest position) and signed speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeightSpeed {
    pub raw: u16,
    pub speed: i16,
}

pub fn parse_height_speed(data: &[u8]) -> Option<HeightSpeed> {
    if data.len() < 4 {
        return None;
    }
    Some(HeightSpeed {
        raw: u16::from_le_bytes([data[0], data[1]]),
        speed: i16::from_le_bytes([data[2], data[3]]),
    })
}

/// Raw counts → millimetres from the floor. `offset_mm` is the height at raw 0 (≈620).
pub fn raw_to_mm(raw: u16, offset_mm: u32) -> u32 {
    raw as u32 / 10 + offset_mm
}

fn preset_subcmd(slot: usize) -> u8 {
    assert!(slot < PRESET_SLOTS, "preset slot out of range");
    0x89 + slot as u8
}

pub fn preset_read_request(slot: usize) -> [u8; 3] {
    dpg_read_request(preset_subcmd(slot))
}

/// DPG sub-command holding the client's user id: `<valid> <16 bytes>`.
pub const DPG_USER_ID: u8 = 0x86;

/// DPG write `7f <subcmd> 80 <payload…>`.
pub fn dpg_write_request(subcmd: u8, payload: &[u8]) -> Vec<u8> {
    [&[0x7f, subcmd, 0x80][..], payload].concat()
}

/// The desk ignores movement commands from a client whose user id isn't
/// marked valid (first byte 1). Returns the payload to write back, if needed.
pub fn user_id_fix(payload: &[u8]) -> Option<Vec<u8>> {
    match payload.split_first() {
        Some((&1, _)) | None => None,
        Some((_, id)) => Some([&[1u8][..], id].concat()),
    }
}

/// DPG query `7f <subcmd> 00`; the desk answers by notification.
pub fn dpg_read_request(subcmd: u8) -> [u8; 3] {
    [0x7f, subcmd, 0x00]
}

pub fn preset_write_request(slot: usize, raw: u16) -> [u8; 6] {
    let [lo, hi] = raw.to_le_bytes();
    [0x7f, preset_subcmd(slot), 0x80, 0x01, lo, hi]
}

/// A DPG reply is `01 <len> <payload…>`; returns the payload.
pub fn parse_dpg_reply(data: &[u8]) -> Option<&[u8]> {
    if data.len() < 2 || data[0] != 0x01 {
        return None;
    }
    let len = data[1] as usize;
    data.get(2..2 + len.min(data.len() - 2))
}

/// Preset payload is `<valid> <lo> <hi> …`; `None` when the slot is empty.
pub fn parse_preset_payload(payload: &[u8]) -> Option<u16> {
    if payload.len() < 3 || payload[0] == 0 {
        return None;
    }
    Some(u16::from_le_bytes([payload[1], payload[2]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_examples_from_doc() {
        let hs = parse_height_speed(&[0xb9, 0x03, 0x00, 0x00]).unwrap(); // raw 953
        assert_eq!(hs.raw, 953);
        assert_eq!(raw_to_mm(hs.raw, 620), 715);
        assert_eq!(raw_to_mm(2344, 620), 854);
    }

    #[test]
    fn negative_speed() {
        let hs = parse_height_speed(&[0x00, 0x01, 0xf6, 0xff]).unwrap();
        assert_eq!(hs.speed, -10);
    }

    #[test]
    fn preset_requests() {
        assert_eq!(preset_read_request(0), [0x7f, 0x89, 0x00]);
        assert_eq!(preset_read_request(2), [0x7f, 0x8b, 0x00]);
        assert_eq!(
            preset_write_request(1, 0x151b),
            [0x7f, 0x8a, 0x80, 0x01, 0x1b, 0x15]
        );
    }

    #[test]
    fn user_id_is_marked_valid() {
        let read = [0x00, 0x75, 0x41, 0xf0];
        let fix = user_id_fix(&read).unwrap();
        assert_eq!(fix, [0x01, 0x75, 0x41, 0xf0]);
        assert_eq!(dpg_write_request(DPG_USER_ID, &fix), [0x7f, 0x86, 0x80, 0x01, 0x75, 0x41, 0xf0]);
        assert_eq!(user_id_fix(&fix), None);
    }

    #[test]
    fn preset_reply_from_doc() {
        let reply = [0x01, 0x07, 0x01, 0x61, 0x15, 0, 0, 0, 0];
        let payload = parse_dpg_reply(&reply).unwrap();
        assert_eq!(parse_preset_payload(payload), Some(0x1561));
        assert_eq!(parse_dpg_reply(&[0x01, 0x00]), Some(&[][..]));
    }
}
