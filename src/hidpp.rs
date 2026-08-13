//! HID++ 2.0 long-report feature calls (Solaar / LogiTux layout).

use std::time::{Duration, Instant};

use thiserror::Error;

use crate::hidraw::HidDevice;

pub const REPORT_SHORT: u8 = 0x10;
pub const REPORT_LONG: u8 = 0x11;
pub const LONG_LEN: usize = 20;
pub const DEVICE_INDEX_DIRECT: u8 = 0xff;
pub const ROOT_INDEX: u8 = 0x00;

pub const FN_GET_FEATURE: u8 = 0x00;
pub const FN_PING: u8 = 0x10;

const OP_TIMEOUT: Duration = Duration::from_millis(2000);
const PROBE_TIMEOUT: Duration = Duration::from_millis(300);

#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Io(String),
    #[error("The mouse rejected that request. Unplug the Lightspeed receiver and retry.")]
    Device { code: u8 },
    #[error("Timed out waiting for the mouse. Move it and retry.")]
    Timeout,
}

impl From<anyhow::Error> for Error {
    fn from(value: anyhow::Error) -> Self {
        Error::Io(value.to_string())
    }
}

pub struct Conn {
    dev: HidDevice,
    next_sw: u8,
    timeout: Duration,
    /// Software ID of a call that timed out. Skipped on the next alloc so a
    /// late reply cannot be matched as a later request after wrap (1..=15).
    poisoned_sw: Option<u8>,
}

impl Conn {
    pub fn open(dev: HidDevice) -> Self {
        Self {
            dev,
            next_sw: 1,
            timeout: OP_TIMEOUT,
            poisoned_sw: None,
        }
    }

    pub fn set_probe_timeout(&mut self) {
        self.timeout = PROBE_TIMEOUT;
    }

    pub fn set_op_timeout(&mut self) {
        self.timeout = OP_TIMEOUT;
    }

    fn drain(&mut self) {
        let mut buf = [0u8; 32];
        loop {
            match self.dev.read_timeout(&mut buf, Duration::ZERO) {
                Ok(0) | Err(_) => break,
                Ok(_) => continue,
            }
        }
    }

    fn alloc_sw(&mut self) -> u8 {
        let start = self.next_sw;
        loop {
            let id = self.next_sw;
            self.next_sw += 1;
            if self.next_sw > 0x0f {
                self.next_sw = 1;
            }
            if self.poisoned_sw != Some(id) {
                return id;
            }
            if self.next_sw == start {
                return id;
            }
        }
    }

    /// `function` is pre-shifted (0x00, 0x10, …). Returns parameter bytes.
    pub fn call(&mut self, device_index: u8, feature_index: u8, function: u8, params: &[u8]) -> Result<Vec<u8>, Error> {
        if params.len() > LONG_LEN - 4 {
            return Err(Error::Io(format!("too many HID++ parameters ({})", params.len())));
        }
        self.drain();
        let sw = self.alloc_sw();
        let func_sw = (function & 0xf0) | sw;
        let mut report = [0u8; LONG_LEN];
        report[0] = REPORT_LONG;
        report[1] = device_index;
        report[2] = feature_index;
        report[3] = func_sw;
        report[4..4 + params.len()].copy_from_slice(params);
        self.dev.write_all(&report)?;

        let deadline = Instant::now() + self.timeout;
        let mut buf = [0u8; 32];
        loop {
            let remain = deadline.saturating_duration_since(Instant::now());
            if remain.is_zero() {
                self.drain();
                self.poisoned_sw = Some(sw);
                return Err(Error::Timeout);
            }
            let n = self.dev.read_timeout(&mut buf, remain)?;
            if n < 4 {
                continue;
            }
            let id = buf[0];
            if id != REPORT_SHORT && id != REPORT_LONG {
                continue;
            }
            if buf[1] != device_index {
                continue;
            }
            if id == REPORT_SHORT && n >= 6 && buf[2] == 0xff {
                if buf[3] == feature_index && buf[4] == func_sw {
                    self.poisoned_sw = None;
                    return Err(Error::Device { code: buf[5] });
                }
                continue;
            }
            if buf[2] == feature_index && buf[3] == func_sw {
                self.poisoned_sw = None;
                return Ok(buf[4..n].to_vec());
            }
        }
    }

    pub fn ping(&mut self, device_index: u8) -> Result<(u8, u8), Error> {
        let resp = self.call(device_index, ROOT_INDEX, FN_PING, &[0x00, 0x00, 0xaa])?;
        if resp.len() < 2 {
            return Err(Error::Io("short ping response".into()));
        }
        Ok((resp[0], resp[1]))
    }

    pub fn get_feature(&mut self, device_index: u8, feature_id: u16) -> Result<Option<u8>, Error> {
        let params = [(feature_id >> 8) as u8, feature_id as u8];
        let resp = self.call(device_index, ROOT_INDEX, FN_GET_FEATURE, &params)?;
        if resp.is_empty() || resp[0] == 0 {
            return Ok(None);
        }
        Ok(Some(resp[0]))
    }
}
