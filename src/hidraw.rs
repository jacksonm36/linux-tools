//! Linux hidraw enumeration and I/O for HID++ long reports.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};

pub const VENDOR_LOGITECH: u16 = 0x046d;
pub const PRODUCT_RECEIVER_SL2: u16 = 0xc54d;
pub const PRODUCT_WIRED_SL2: u16 = 0xc09b;

#[derive(Debug, Clone)]
pub struct HidInfo {
    pub path: PathBuf,
    pub vendor_id: u16,
    pub product_id: u16,
    #[allow(dead_code)]
    pub name: String,
    #[allow(dead_code)]
    pub serial: String,
}

pub struct HidDevice {
    file: File,
    #[allow(dead_code)]
    pub info: HidInfo,
}

pub fn enumerate(vendor_id: u16, product_id: u16) -> Result<Vec<HidInfo>> {
    let mut out = Vec::new();
    let class = Path::new("/sys/class/hidraw");
    if !class.exists() {
        return Ok(out);
    }
    let mut entries: Vec<_> = fs::read_dir(class)
        .with_context(|| "read /sys/class/hidraw")?
        .filter_map(|e| e.ok())
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let Some(node) = name.to_str() else {
            continue;
        };
        if !node.starts_with("hidraw") {
            continue;
        }
        let uevent = entry.path().join("device/uevent");
        let Ok(text) = fs::read_to_string(&uevent) else {
            continue;
        };
        let Some(info) = parse_uevent(node, &text) else {
            continue;
        };
        if info.vendor_id == vendor_id && info.product_id == product_id {
            out.push(info);
        }
    }
    Ok(out)
}

fn parse_uevent(node: &str, text: &str) -> Option<HidInfo> {
    let mut vendor_id = 0u16;
    let mut product_id = 0u16;
    let mut name = String::new();
    let mut serial = String::new();
    let mut saw_id = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("HID_ID=") {
            // bus:vendor:product, all hex, vendor/product are 8 digits.
            let parts: Vec<&str> = rest.split(':').collect();
            if parts.len() != 3 {
                continue;
            }
            vendor_id = u16::from_str_radix(parts[1], 16).ok()?;
            product_id = u16::from_str_radix(parts[2], 16).ok()?;
            saw_id = true;
        } else if let Some(rest) = line.strip_prefix("HID_NAME=") {
            name = rest.to_string();
        } else if let Some(rest) = line.strip_prefix("HID_UNIQ=") {
            serial = rest.to_string();
        }
    }
    if !saw_id {
        return None;
    }
    Some(HidInfo {
        path: PathBuf::from(format!("/dev/{node}")),
        vendor_id,
        product_id,
        name,
        serial,
    })
}

impl HidDevice {
    pub fn open(info: HidInfo) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&info.path)
            .with_context(|| format!("open {}", info.path.display()))?;
        Ok(Self { file, info })
    }

    pub fn write_all(&mut self, buf: &[u8]) -> Result<()> {
        self.file.write_all(buf).map_err(|e| anyhow!("hidraw write: {e}"))
    }

    pub fn read_timeout(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
        let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        let mut fds = [libc::pollfd {
            fd: self.file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        }];
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 1, ms) };
        if n < 0 {
            return Err(anyhow!("hidraw poll: {}", std::io::Error::last_os_error()));
        }
        if n == 0 {
            return Ok(0);
        }
        match self.file.read(buf) {
            Ok(n) => Ok(n),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(0),
            Err(e) => Err(anyhow!("hidraw read: {e}")),
        }
    }
}
