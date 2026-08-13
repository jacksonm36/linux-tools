//! Onboard profile format 7 (GPX Superlight 2 / libratbag GPXSL2).

use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Msg(String),
}

pub const RATE_TO_HZ: [u16; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];

pub fn hz_to_index(hz: u16) -> Option<u8> {
    RATE_TO_HZ.iter().position(|&v| v == hz).map(|i| i as u8)
}

pub fn index_to_hz(index: u8) -> Option<u16> {
    RATE_TO_HZ.get(index as usize).copied()
}

/// CRC-16/CCITT-FALSE (init 0xFFFF, poly 0x1021), matching Solaar `crc16`.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xffff;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

pub fn sector_crc_ok(sector: &[u8]) -> bool {
    if sector.len() < 3 {
        return false;
    }
    let (body, crc_bytes) = sector.split_at(sector.len() - 2);
    crc16(body) == u16::from_be_bytes([crc_bytes[0], crc_bytes[1]])
}

#[derive(Debug, Clone)]
pub struct Slot {
    pub offset: usize,
    pub x: u16,
    pub y: u16,
    pub lod: u8,
}

#[derive(Debug, Clone)]
pub struct Format7 {
    pub rate: u8,
    #[allow(dead_code)]
    pub wired_rate: u8,
    pub default_slot: u8,
    pub slots: Vec<Slot>,
}

pub fn parse_format7(body: &[u8]) -> Result<Format7, Error> {
    if body.len() < 29 {
        return Err(Error::Msg("Onboard profile is too short.".into()));
    }
    let mut slots = Vec::with_capacity(5);
    for i in 0..5 {
        let off = 4 + i * 5;
        let x = u16::from_le_bytes([body[off], body[off + 1]]);
        let y = u16::from_le_bytes([body[off + 2], body[off + 3]]);
        slots.push(Slot {
            offset: off,
            x,
            y,
            lod: body[off + 4],
        });
    }
    Ok(Format7 {
        rate: body[0],
        wired_rate: body[1],
        default_slot: body[2],
        slots,
    })
}

pub fn patch_onboard_sector(sector: &[u8], dpi: Option<u16>, rate_index: Option<u8>) -> Result<Vec<u8>, Error> {
    if !sector_crc_ok(sector) {
        return Err(Error::Msg("Onboard profile CRC is invalid. Refusing to write.".into()));
    }
    let mut body = sector[..sector.len() - 2].to_vec();
    let parsed = parse_format7(&body)?;
    if let Some(idx) = rate_index {
        if index_to_hz(idx).is_none() {
            return Err(Error::Msg(format!("Unsupported rate index {idx}")));
        }
        body[0] = idx;
    }
    if let Some(dpi) = dpi {
        if !(50..=32000).contains(&dpi) {
            return Err(Error::Msg("DPI out of range.".into()));
        }
        let idx = parsed.default_slot as usize;
        let chosen = match parsed.slots.get(idx) {
            Some(slot) if slot.x != 0 => Some((idx, slot.clone())),
            _ => parsed
                .slots
                .iter()
                .enumerate()
                .find(|(_, slot)| slot.x != 0)
                .map(|(i, slot)| (i, slot.clone())),
        };
        let Some((slot_idx, slot)) = chosen else {
            return Err(Error::Msg("No usable DPI slot in onboard profile.".into()));
        };
        body[2] = slot_idx as u8;
        body[slot.offset..slot.offset + 2].copy_from_slice(&dpi.to_le_bytes());
        body[slot.offset + 2..slot.offset + 4].copy_from_slice(&dpi.to_le_bytes());
    }
    let crc = crc16(&body);
    body.extend_from_slice(&crc.to_be_bytes());
    if !sector_crc_ok(&body) {
        return Err(Error::Msg("Failed to compute a valid profile CRC.".into()));
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_sector(dpi: u16, rate: u8, default_slot: u8) -> Vec<u8> {
        let mut body = vec![0u8; 253];
        body[0] = rate;
        body[1] = rate;
        body[2] = default_slot;
        let stages = [800u16, 1200, 1600, 2400, 3200];
        for (i, &stage) in stages.iter().enumerate() {
            let off = 4 + i * 5;
            let val = if i == default_slot as usize { dpi } else { stage };
            body[off..off + 2].copy_from_slice(&val.to_le_bytes());
            body[off + 2..off + 4].copy_from_slice(&val.to_le_bytes());
            body[off + 4] = 1;
        }
        let crc = crc16(&body);
        body.extend_from_slice(&crc.to_be_bytes());
        body
    }

    #[test]
    fn crc_roundtrip() {
        let sector = sample_sector(1600, 4, 2);
        assert!(sector_crc_ok(&sector));
        assert_eq!(sector.len(), 255);
    }

    #[test]
    fn patch_dpi_and_rate() {
        let sector = sample_sector(1600, 4, 2);
        let patched = patch_onboard_sector(&sector, Some(2400), Some(5)).unwrap();
        assert!(sector_crc_ok(&patched));
        let parsed = parse_format7(&patched[..patched.len() - 2]).unwrap();
        assert_eq!(parsed.rate, 5);
        assert_eq!(parsed.slots[2].x, 2400);
        assert_eq!(parsed.slots[2].y, 2400);
        assert_eq!(parsed.default_slot, 2);
        assert_eq!(index_to_hz(5), Some(4000));
    }

    #[test]
    fn patch_empty_default_slot_retargets() {
        let mut body = vec![0u8; 253];
        body[0] = 4;
        body[1] = 3;
        body[2] = 0;
        let stages = [0u16, 1200, 1600, 2400, 3200];
        for (i, &stage) in stages.iter().enumerate() {
            let off = 4 + i * 5;
            body[off..off + 2].copy_from_slice(&stage.to_le_bytes());
            body[off + 2..off + 4].copy_from_slice(&stage.to_le_bytes());
            body[off + 4] = 1;
        }
        let crc = crc16(&body);
        body.extend_from_slice(&crc.to_be_bytes());
        let patched = patch_onboard_sector(&body, Some(1800), None).unwrap();
        let parsed = parse_format7(&patched[..patched.len() - 2]).unwrap();
        assert_eq!(parsed.default_slot, 1);
        assert_eq!(parsed.slots[0].x, 0);
        assert_eq!(parsed.slots[1].x, 1800);
        assert_eq!(parsed.slots[1].y, 1800);
    }
}
