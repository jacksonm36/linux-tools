//! Superlight 2 HID++ device: snapshot + onboard apply.

use anyhow::{anyhow, bail, Result};

use crate::hidpp::{self, Conn};
use crate::hidraw::{self, HidDevice, PRODUCT_RECEIVER_SL2, PRODUCT_WIRED_SL2, VENDOR_LOGITECH};
use crate::profile::{self, Format7, Slot};

const WPID: &str = "40A9";

const FEAT_FW: u16 = 0x0003;
const FEAT_NAME: u16 = 0x0005;
const FEAT_BATTERY: u16 = 0x1004;
const FEAT_DPI: u16 = 0x2202;
const FEAT_MODE_STATUS: u16 = 0x8090;
const FEAT_ONBOARD: u16 = 0x8100;

const SWITCH_STATUS1_BIT: u8 = 0x02;

pub const SWITCH_OPTICAL: &str = "optical";
pub const SWITCH_MECHANICAL: &str = "mechanical";

pub struct Mouse {
    conn: Conn,
    index: u8,
    feat_dpi: u8,
    feat_onboard: u8,
    feat_mode: Option<u8>,
    feat_battery: Option<u8>,
    feat_name: Option<u8>,
    feat_fw: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct Battery {
    pub percent: u8,
}

#[derive(Debug, Clone)]
pub struct SwitchMode {
    pub mode: String,
    pub label: String,
    pub status0: u8,
    pub status1: u8,
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub name: String,
    pub wpid: String,
    pub serial: String,
    pub dpi: u16,
    pub dpi_y: u16,
    pub lod: String,
    pub mode: String,
    pub profile_fmt: u8,
    pub rate_index: u8,
    pub rate_hz: Option<u16>,
    pub default_slot: u8,
    pub slots: Vec<Slot>,
    pub sector_id: u16,
    #[allow(dead_code)]
    pub sector_size: usize,
    pub battery: Option<Battery>,
    pub switches: Option<SwitchMode>,
    pub sector: Vec<u8>,
}

impl Mouse {
    pub fn open() -> Result<Self> {
        let mut last_offline = false;

        let wired = hidraw::enumerate(VENDOR_LOGITECH, PRODUCT_WIRED_SL2).unwrap_or_default();
        for info in wired {
            if let Ok(dev) = HidDevice::open(info) {
                let mut conn = Conn::open(dev);
                conn.set_probe_timeout();
                if conn.ping(hidpp::DEVICE_INDEX_DIRECT).is_ok() {
                    conn.set_op_timeout();
                    return Self::from_conn(conn, hidpp::DEVICE_INDEX_DIRECT);
                }
                last_offline = true;
            }
        }

        let recv = hidraw::enumerate(VENDOR_LOGITECH, PRODUCT_RECEIVER_SL2).unwrap_or_default();
        if recv.is_empty() && !last_offline {
            bail!("No PRO X 2 found. Plug in the Lightspeed receiver.");
        }
        for info in recv {
            let Ok(dev) = HidDevice::open(info) else {
                continue;
            };
            let mut conn = Conn::open(dev);
            conn.set_probe_timeout();
            let mut found = None;
            for idx in 1u8..=6 {
                if conn.ping(idx).is_err() {
                    continue;
                }
                conn.set_op_timeout();
                let dpi_ok = conn.get_feature(idx, FEAT_DPI).ok().flatten().is_some();
                let onboard_ok = conn.get_feature(idx, FEAT_ONBOARD).ok().flatten().is_some();
                if dpi_ok && onboard_ok {
                    found = Some(idx);
                    break;
                }
                conn.set_probe_timeout();
            }
            if let Some(idx) = found {
                conn.set_op_timeout();
                return Self::from_conn(conn, idx);
            }
            last_offline = true;
        }

        if last_offline {
            bail!("PRO X 2 is offline. Move the mouse and retry.");
        }
        bail!("No PRO X 2 found. Plug in the Lightspeed receiver.");
    }

    fn from_conn(mut conn: Conn, index: u8) -> Result<Self> {
        let feat_dpi = conn
            .get_feature(index, FEAT_DPI)?
            .ok_or_else(|| anyhow!("Mouse is missing DPI feature 0x2202."))?;
        let feat_onboard = conn
            .get_feature(index, FEAT_ONBOARD)?
            .ok_or_else(|| anyhow!("Mouse is missing onboard profiles (0x8100)."))?;
        let feat_mode = conn.get_feature(index, FEAT_MODE_STATUS).ok().flatten();
        let feat_battery = conn.get_feature(index, FEAT_BATTERY).ok().flatten();
        let feat_name = conn.get_feature(index, FEAT_NAME).ok().flatten();
        let feat_fw = conn.get_feature(index, FEAT_FW).ok().flatten();
        Ok(Self {
            conn,
            index,
            feat_dpi,
            feat_onboard,
            feat_mode,
            feat_battery,
            feat_name,
            feat_fw,
        })
    }

    fn call(&mut self, feature: u8, function: u8, params: &[u8]) -> Result<Vec<u8>> {
        Ok(self.conn.call(self.index, feature, function, params)?)
    }

    fn read_ids(&mut self) -> (String, String) {
        let Some(feat) = self.feat_fw else {
            return (WPID.to_string(), String::new());
        };
        let Ok(ids) = self.call(feat, 0x00, &[]) else {
            return (WPID.to_string(), String::new());
        };
        if ids.len() < 13 {
            return (WPID.to_string(), String::new());
        }
        let unit = ids[1..5].iter().map(|b| format!("{b:02X}")).collect::<String>();
        let model = &ids[7..13];
        let bits = ids[6];
        let mut offset = 0usize;
        let mut wpid = WPID.to_string();
        for (transport, flag) in [("btid", 0x01u8), ("btleid", 0x02), ("wpid", 0x04), ("usbid", 0x08)] {
            if bits & flag != 0 && offset + 2 <= model.len() {
                let id = format!("{:02X}{:02X}", model[offset], model[offset + 1]);
                if transport == "wpid" {
                    wpid = id;
                }
                offset += 2;
            }
        }
        (wpid, unit)
    }

    fn read_name(&mut self) -> String {
        let Some(feat) = self.feat_name else {
            return "PRO X 2".into();
        };
        let Ok(len_reply) = self.call(feat, 0x00, &[]) else {
            return "PRO X 2".into();
        };
        if len_reply.is_empty() {
            return "PRO X 2".into();
        }
        let name_len = len_reply[0] as usize;
        let mut name = Vec::new();
        while name.len() < name_len {
            let Ok(frag) = self.call(feat, 0x10, &[name.len() as u8]) else {
                break;
            };
            if frag.is_empty() {
                break;
            }
            let take = (name_len - name.len()).min(frag.len());
            name.extend_from_slice(&frag[..take]);
        }
        String::from_utf8_lossy(&name).trim_end_matches('\0').trim().to_string()
    }

    fn read_dpi(&mut self) -> Result<(u16, u16, String)> {
        let reply = self.call(self.feat_dpi, 0x50, &[0x00])?;
        if reply.len() < 10 {
            bail!("DPI read failed (feature 0x2202).");
        }
        let x1 = u16::from_be_bytes([reply[1], reply[2]]);
        let x2 = u16::from_be_bytes([reply[3], reply[4]]);
        let y1 = u16::from_be_bytes([reply[5], reply[6]]);
        let y2 = u16::from_be_bytes([reply[7], reply[8]]);
        let x = if x1 != 0 { x1 } else { x2 };
        let y = if y1 != 0 { y1 } else { y2 };
        let lod = match reply[9] {
            0 => "LOW",
            1 => "MEDIUM",
            2 => "HIGH",
            n => return Ok((x, y, n.to_string())),
        };
        Ok((x, y, lod.into()))
    }

    fn read_battery(&mut self) -> Option<Battery> {
        let feat = self.feat_battery?;
        let report = self.call(feat, 0x10, &[]).ok()?;
        if report.is_empty() {
            return None;
        }
        Some(Battery { percent: report[0] })
    }

    fn read_switch_mode(&mut self) -> Option<SwitchMode> {
        let feat = self.feat_mode?;
        let status = self.call(feat, 0x00, &[]).ok()?;
        if status.len() < 2 {
            return None;
        }
        let status1 = status[1];
        let mechanical = status1 & SWITCH_STATUS1_BIT != 0;
        let mode = if mechanical {
            SWITCH_MECHANICAL
        } else {
            SWITCH_OPTICAL
        };
        Some(SwitchMode {
            mode: mode.into(),
            label: if mechanical { "Mechanical" } else { "Optical" }.into(),
            status0: status[0],
            status1,
        })
    }

    pub fn write_switch_mode(&mut self, mode: &str) -> Result<()> {
        let feat = self
            .feat_mode
            .ok_or_else(|| anyhow!("This mouse does not expose LIGHTFORCE (0x8090)."))?;
        if mode != SWITCH_OPTICAL && mode != SWITCH_MECHANICAL {
            bail!("Unknown switch mode {mode:?}");
        }
        let status1 = if mode == SWITCH_MECHANICAL {
            SWITCH_STATUS1_BIT
        } else {
            0x00
        };
        let mut payload = vec![0u8; 16];
        payload[1] = status1;
        payload[3] = SWITCH_STATUS1_BIT;
        self.call(feat, 0x10, &payload)?;
        if let Some(after) = self.read_switch_mode() {
            if after.mode != mode {
                bail!("Switch mode did not stick (wanted {mode}, mouse reports {}).", after.mode);
            }
        }
        Ok(())
    }

    fn onboard_info(&mut self) -> Result<(u8, u8, usize, Vec<(u16, u8)>)> {
        let info = self.call(self.feat_onboard, 0x00, &[])?;
        if info.len() < 10 {
            bail!("Onboard profiles feature not available.");
        }
        let profile_fmt = info[1];
        let size = u16::from_be_bytes([info[7], info[8]]) as usize;
        let mode_reply = self.call(self.feat_onboard, 0x20, &[])?;
        let mode = mode_reply.first().copied().unwrap_or(0);
        let headers = self.profile_headers()?;
        Ok((mode, profile_fmt, size, headers))
    }

    fn profile_headers(&mut self) -> Result<Vec<(u16, u8)>> {
        let mut headers = Vec::new();
        let mut chunk = self.call(self.feat_onboard, 0x50, &[0, 0, 0, 0])?;
        let mut s_hi = 0u8;
        if chunk.len() >= 4 && (chunk[..4] == [0, 0, 0, 0] || chunk[..4] == [0xff, 0xff, 0xff, 0xff]) {
            chunk = self.call(self.feat_onboard, 0x50, &[0x01, 0, 0, 0])?;
            s_hi = 0x01;
        }
        let mut i = 0u8;
        loop {
            if chunk.len() < 3 {
                break;
            }
            if chunk[0] == 0xff && chunk[1] == 0xff {
                break;
            }
            let sector = u16::from_be_bytes([chunk[0], chunk[1]]);
            headers.push((sector, chunk[2]));
            i = i.saturating_add(1);
            let off = i.saturating_mul(4);
            chunk = self.call(self.feat_onboard, 0x50, &[s_hi, 0, 0, off])?;
            if i > 16 {
                break;
            }
        }
        Ok(headers)
    }

    pub fn set_onboard_enabled(&mut self, enabled: bool, profile: u16) -> Result<()> {
        if enabled {
            self.call(self.feat_onboard, 0x10, &[0x01])?;
            self.call(self.feat_onboard, 0x30, &[(profile >> 8) as u8, profile as u8])?;
        } else {
            self.call(self.feat_onboard, 0x10, &[0x02])?;
        }
        Ok(())
    }

    fn read_sector(&mut self, sector: u16, size: usize) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut o = 0usize;
        while o < size.saturating_sub(15) {
            let chunk = self.read_sector_chunk(sector, o)?;
            bytes.extend_from_slice(&chunk);
            o += 16;
        }
        let chunk = self.read_sector_chunk(sector, size.saturating_sub(16))?;
        let start = 16 + o - size;
        if start < chunk.len() {
            bytes.extend_from_slice(&chunk[start..]);
        }
        if bytes.len() > size {
            bytes.truncate(size);
        }
        Ok(bytes)
    }

    fn read_sector_chunk(&mut self, sector: u16, offset: usize) -> Result<[u8; 16]> {
        let params = [
            (sector >> 8) as u8,
            sector as u8,
            (offset >> 8) as u8,
            offset as u8,
        ];
        let chunk = self.call(self.feat_onboard, 0x50, &params)?;
        let mut out = [0u8; 16];
        let n = chunk.len().min(16);
        out[..n].copy_from_slice(&chunk[..n]);
        Ok(out)
    }

    fn write_sector(&mut self, sector: u16, data: &[u8]) -> Result<bool> {
        let current = self.read_sector(sector, data.len())?;
        if current.len() >= 2 && data.len() >= 2 && current[..current.len() - 2] == data[..data.len() - 2] {
            return Ok(false);
        }
        let params = [
            (sector >> 8) as u8,
            sector as u8,
            0,
            0,
            (data.len() >> 8) as u8,
            data.len() as u8,
        ];
        self.call(self.feat_onboard, 0x60, &params)?;
        let mut o = 0usize;
        while o < data.len().saturating_sub(1) {
            let end = (o + 16).min(data.len());
            self.call(self.feat_onboard, 0x70, &data[o..end])?;
            o += 16;
        }
        self.call(self.feat_onboard, 0x80, &[])?;
        Ok(true)
    }

    pub fn snapshot(&mut self) -> Result<Snapshot> {
        let (dpi, dpi_y, lod) = self.read_dpi()?;
        let (mode_n, profile_fmt, size, headers) = self.onboard_info()?;
        let sector_id = headers.first().map(|h| h.0).unwrap_or(1);
        let data = self.read_sector(sector_id, size)?;
        if !profile::sector_crc_ok(&data) {
            bail!("Onboard profile CRC is invalid. Replug the mouse and retry.");
        }
        let parsed: Format7 = profile::parse_format7(&data[..data.len() - 2])?;
        let (wpid, unit) = self.read_ids();
        let mut name = self.read_name();
        if name.is_empty() {
            name = "PRO X 2".into();
        }
        let mode = match mode_n {
            1 => "onboard",
            2 => "host",
            _ => "unknown",
        };
        Ok(Snapshot {
            name,
            wpid,
            serial: if unit.is_empty() { "Lightspeed".into() } else { unit },
            dpi,
            dpi_y,
            lod,
            mode: mode.into(),
            profile_fmt,
            rate_index: parsed.rate,
            rate_hz: profile::index_to_hz(parsed.rate),
            default_slot: parsed.default_slot,
            slots: parsed.slots,
            sector_id,
            sector_size: size,
            battery: self.read_battery(),
            switches: self.read_switch_mode(),
            sector: data,
        })
    }

    pub fn apply_onboard(&mut self, dpi: Option<u16>, rate_hz: Option<u16>, switch_mode: Option<&str>) -> Result<Snapshot> {
        if dpi.is_none() && rate_hz.is_none() && switch_mode.is_none() {
            bail!("Nothing to change.");
        }
        let before = self.snapshot()?;
        crate::backup::save_auto(&crate::backup::Backup::from_snapshot(&before))?;
        let rate_index = match rate_hz {
            Some(hz) => Some(
                profile::hz_to_index(hz).ok_or_else(|| anyhow!("Unsupported poll rate {hz} Hz"))?,
            ),
            None => None,
        };
        if let Some(mode) = switch_mode {
            self.write_switch_mode(mode)?;
        }
        if dpi.is_some() || rate_hz.is_some() {
            let (mode_n, _, size, headers) = self.onboard_info()?;
            if mode_n != 1 {
                self.set_onboard_enabled(true, 1)?;
            }
            let sector_id = headers.first().map(|h| h.0).unwrap_or(1);
            let data = self.read_sector(sector_id, size)?;
            let patched = profile::patch_onboard_sector(&data, dpi, rate_index)?;
            self.write_sector(sector_id, &patched)?;
            let check = self.read_sector(sector_id, size)?;
            if !profile::sector_crc_ok(&check) {
                bail!("Onboard write readback CRC failed. Replug the mouse.");
            }
            self.set_onboard_enabled(true, 1)?;
        }
        self.snapshot()
    }

    pub fn restore_backup(&mut self, backup: &crate::backup::Backup) -> Result<Snapshot> {
        let before = self.snapshot()?;
        crate::backup::save_auto(&crate::backup::Backup::from_snapshot(&before))?;
        let sector = backup.sector_bytes()?;
        let (mode_n, _, size, headers) = self.onboard_info()?;
        if size != 0 && sector.len() != size {
            bail!(
                "Backup size {} does not match mouse sector {}.",
                sector.len(),
                size
            );
        }
        if mode_n != 1 {
            self.set_onboard_enabled(true, 1)?;
        }
        let sector_id = headers.first().map(|h| h.0).unwrap_or(backup.sector_id);
        self.write_sector(sector_id, &sector)?;
        let check = self.read_sector(sector_id, sector.len())?;
        if !profile::sector_crc_ok(&check) {
            bail!("Restore readback CRC failed. Replug the mouse.");
        }
        if let Some(mode) = backup.switch.as_deref() {
            self.write_switch_mode(mode)?;
        }
        self.set_onboard_enabled(true, 1)?;
        self.snapshot()
    }
}

pub fn snapshot() -> Result<Snapshot> {
    Mouse::open()?.snapshot()
}

pub fn apply_onboard(dpi: Option<u16>, rate_hz: Option<u16>, switch_mode: Option<&str>) -> Result<Snapshot> {
    Mouse::open()?.apply_onboard(dpi, rate_hz, switch_mode)
}

pub fn restore_backup() -> Result<Snapshot> {
    let backup = crate::backup::load_user()?;
    Mouse::open()?.restore_backup(&backup)
}

pub fn save_user_backup() -> Result<std::path::PathBuf> {
    let snap = snapshot()?;
    crate::backup::save_user(&crate::backup::Backup::from_snapshot(&snap))
}

pub fn set_profile(onboard: bool) -> Result<()> {
    Mouse::open()?.set_onboard_enabled(onboard, 1)
}
