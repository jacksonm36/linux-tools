# Superlight 2 (`gpx2-ctl`)

Linux GUI + CLI for the **Logitech G PRO X Superlight 2**. It writes **DPI**, **poll rate**, and **LIGHTFORCE** (optical / mechanical) into **onboard profile 1** — the same flash G HUB uses — so 2000 / 4000 / 8000 Hz stay set after you close the app.

Piper and libratbag do not support this mouse’s onboard format **7**. Host-mode poll-rate writes via HID++ `0x8061` do not stick. This tool patches onboard sector byte 0 (the wireless report-rate index), then writes the sector with a valid CRC.

There are two implementations in this tree:

| | Python | Rust (`superlight-2-rust`) |
|---|---|---|
| GUI | PySide6 | egui / eframe |
| HID++ | Solaar `logitech_receiver` | Direct hidraw |
| Typical use | Fallback / reference | Daily driver |

GitHub: [jacksonm36/linux-tools](https://github.com/jacksonm36/linux-tools)  
Branches: [`superlight2-python`](https://github.com/jacksonm36/linux-tools/tree/superlight2-python) · [`superlight2-rust`](https://github.com/jacksonm36/linux-tools/tree/superlight2-rust)

Hardware used here: WPID `40A9`, Lightspeed receiver `046d:c54d`, wired USB `046d:c09b`, serial `572B048D`.

---

## Screenshots

Python GUI at **1600 DPI / 4000 Hz**, checked against a polling-rate test (maximum **3975 Hz**):

![Python Superlight 2 GUI at 4000 Hz next to a polling rate test](docs/screenshots/python-4000hz.png)

Rust GUI at **1600 DPI / 8000 Hz / Optical**, same kind of test (average **4981 Hz**, maximum **7510 Hz**):

![Rust Superlight 2-rust GUI at 8000 Hz next to a polling rate test](docs/screenshots/rust-8000hz.png)

2–8 kHz needs the Lightspeed receiver. Browser tests will not hit a perfect 4000/8000 average; the **peaks** are what confirm the onboard rate.

---

## Features

- Onboard DPI: presets (400–6400), slider, and a typeable custom value (50–32000, steps of 50 on the slider)
- Onboard report rate: 125, 250, 500, 1000, 2000, 4000, 8000 Hz
- LIGHTFORCE: Optical (faster) or Mechanical (saves battery) via HID++ `0x8090` status1 bit 1
- Battery and serial readout
- CRC-16/CCITT-FALSE on the onboard sector: refuse a bad profile, rewrite CRC on patch, read back after write
- **Rust only:** Save / Load on this PC, automatic backup before every flash write, remember window size (Wayland may ignore saved position)

Settings live in the mouse. No background daemon is required after Save.

---

## Requirements

- Linux with `/dev/hidraw*` access (plug in the Lightspeed receiver, or USB-C for wired)
- Close **Solaar**, Piper, and other HID++ tools while this app talks to the mouse — they hold the same hidraw node
- For 2000 / 4000 / 8000 Hz: the Lightspeed receiver, not the charging cable alone
- **Rust:** a toolchain (`rustup` or distro `rust`)
- **Python fallback:** Solaar’s `logitech_receiver` package and PySide6

If open fails with permission denied, add your user to the `input` group (or install a hidraw udev rule) and re-login.

---

## Build and run

### Rust (recommended)

```bash
cargo build --release
./target/release/gpx2-ctl              # GUI
./target/release/gpx2-ctl status
./target/release/gpx2-ctl set --dpi 1600 --rate 2000
./target/release/gpx2-ctl set --rate 8000
./target/release/gpx2-ctl set --switch optical
./target/release/gpx2-ctl backup
./target/release/gpx2-ctl restore
```

Install:

```bash
install -m755 target/release/gpx2-ctl ~/.local/bin/superlight-2-rust
```

The desktop entry **Superlight 2-rust** should use the **full path** in `Exec=` (Plasma often does not see `~/.local/bin` for `.desktop` files):

```
Exec=/home/<user>/.local/bin/superlight-2-rust
```

### Python

```bash
./gpx2-ctl              # GUI if no args
./gpx2-ctl status
./gpx2-ctl set --dpi 1600 --rate 4000
./gpx2-ctl set --switch mechanical
```

If `target/release/gpx2-ctl` exists, the `./gpx2-ctl` wrapper runs the Rust binary instead.

---

## CLI

| Command | What it does |
|---|---|
| `status` | Name, WPID, serial, battery, DPI, poll, LIGHTFORCE, onboard/host |
| `dump` | Slot table + hex dump of sector 1 (`-o file` writes raw bytes) |
| `set --dpi N --rate Hz --switch optical\|mechanical` | Write changed fields (`--dry-run` patches locally only) |
| `profile onboard\|host` | Device mode |
| `backup` / `restore` | Rust: copy live profile to this PC / write it back |
| `gui` | Window (default if you pass no args) |

---

## Local backups (Rust)

- **Save on this PC:** `~/.local/share/superlight-2-rust/saved.json` (DPI, rate, LIGHTFORCE, full 255-byte sector)
- **Before each mouse write:** `~/.local/share/superlight-2-rust/auto/` (latest `before-write.json`, last 8 stamped copies)
- Window geometry: `~/.local/share/superlight-2-rust/app.ron`

---

## Protocol notes

Onboard format 7 (libratbag GPXSL2 layout):

- `[0]` wireless report-rate index (`0`=125 … `3`=1000, `4`=2000, `5`=4000, `6`=8000)
- `[1]` wired rate index
- `[2]` default DPI slot (0-based)
- five `{x_le, y_le, lod}` stages from offset 4
- CRC-16/CCITT-FALSE (init `0xFFFF`, poly `0x1021`) over the body, big-endian last two bytes
- sector size **255**

Do **not** write poll rate through `0x8061` while onboard is enabled (invalid argument). Patch byte 0, `write_sector`, re-enable onboard profile 1.

LIGHTFORCE is **not** MODE STATUS v1 PERFORMANCE. It is `0x8090` status1 bit `0x02`: set = mechanical, clear = optical. The changed-mask must touch only that bit.

HID++ long reports are `0x11` / 20 bytes. Behind the receiver the device index is **1**; wired USB (`046d:c09b`) uses `0xFF`. Receiver PID is `046d:c54d`.

---

## Layout

| Path | Role |
|---|---|
| `src/` | Rust crate (`superlight-2-rust`, binary still named `gpx2-ctl`) |
| `gpx2_ctl.py` / `gui.py` | Python CLI + PySide6 GUI |
| `gpx2-ctl` | Wrapper: release binary if present, else Python |
| `docs/screenshots/` | GUI captures next to polling-rate tests |

---

## Troubleshooting

- **Device busy / timeouts:** quit Solaar and any other copy of this tool, then retry.
- **Only 1000 Hz on a test site:** 2–8 kHz needs the Lightspeed dongle; the cable is charging / wired HID, not the high-rate path.
- **Peaks look right, average does not:** expected in a browser. The mouse is reporting at the onboard rate; the page is not sampling every packet.
- **Permission denied on hidraw:** group/udev, then unplug and replug the receiver.

---

## License

MIT
