//! Local backups of onboard profile + LIGHTFORCE.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::profile;

const APP_DIR: &str = "superlight-2-rust";
const USER_FILE: &str = "saved.json";
const AUTO_LATEST: &str = "before-write.json";
const AUTO_KEEP: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Backup {
    pub saved_at: u64,
    pub name: String,
    pub wpid: String,
    pub serial: String,
    pub dpi: u16,
    pub rate_hz: Option<u16>,
    pub switch: Option<String>,
    pub sector_id: u16,
    pub sector_hex: String,
}

impl Backup {
    pub fn from_snapshot(snap: &crate::mouse::Snapshot) -> Self {
        Self {
            saved_at: unix_secs(),
            name: snap.name.clone(),
            wpid: snap.wpid.clone(),
            serial: snap.serial.clone(),
            dpi: snap.dpi,
            rate_hz: snap.rate_hz,
            switch: snap.switches.as_ref().map(|s| s.mode.clone()),
            sector_id: snap.sector_id,
            sector_hex: to_hex(&snap.sector),
        }
    }

    pub fn sector_bytes(&self) -> Result<Vec<u8>> {
        let data = from_hex(&self.sector_hex)?;
        if !profile::sector_crc_ok(&data) {
            bail!("Backup CRC is invalid.");
        }
        Ok(data)
    }
}

pub fn data_dir() -> Result<PathBuf> {
    let base = if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        PathBuf::from(xdg)
    } else {
        let home = std::env::var("HOME").context("HOME is not set")?;
        PathBuf::from(home).join(".local/share")
    };
    Ok(base.join(APP_DIR))
}

pub fn user_path() -> Result<PathBuf> {
    Ok(data_dir()?.join(USER_FILE))
}

pub fn user_exists() -> bool {
    user_path().map(|p| p.is_file()).unwrap_or(false)
}

pub fn save_user(backup: &Backup) -> Result<PathBuf> {
    let path = user_path()?;
    write_json(&path, backup)?;
    Ok(path)
}

pub fn load_user() -> Result<Backup> {
    read_json(&user_path()?)
}

pub fn save_auto(backup: &Backup) -> Result<PathBuf> {
    let dir = data_dir()?.join("auto");
    fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let latest = dir.join(AUTO_LATEST);
    write_json(&latest, backup)?;
    let stamped = dir.join(format!("{}_{}.json", backup.saved_at, sanitize(&backup.serial)));
    write_json(&stamped, backup)?;
    prune_auto(&dir)?;
    Ok(latest)
}

fn prune_auto(dir: &Path) -> Result<()> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .with_context(|| format!("read {}", dir.display()))?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.extension().and_then(|s| s.to_str()) == Some("json")
                && p.file_name().and_then(|s| s.to_str()) != Some(AUTO_LATEST)
        })
        .collect();
    files.sort();
    let extra = files.len().saturating_sub(AUTO_KEEP);
    for path in files.into_iter().take(extra) {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

fn write_json(path: &Path, backup: &Backup) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let body = serde_json::to_vec_pretty(backup).context("encode backup")?;
    fs::write(path, body).with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

fn read_json(path: &Path) -> Result<Backup> {
    let body = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    serde_json::from_slice(&body).with_context(|| format!("parse {}", path.display()))
}

fn unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sanitize(serial: &str) -> String {
    serial
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn to_hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(text: &str) -> Result<Vec<u8>> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) {
        bail!("Backup sector hex is truncated.");
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|e| anyhow!("Backup sector hex: {e}")))
        .collect()
}
