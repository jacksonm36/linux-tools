# Superlight 2-rust

Linux GUI + CLI for the Logitech G Pro X Superlight 2. Writes **DPI**, **poll rate**, and **LIGHTFORCE** into onboard profile 1 (the same memory G HUB uses), so 2000/4000/8000 Hz can stay set.

## Rust (native)

```bash
cargo build --release
./target/release/gpx2-ctl              # GUI
./target/release/gpx2-ctl status
./target/release/gpx2-ctl set --dpi 1600 --rate 2000
./target/release/gpx2-ctl set --rate 4000
./target/release/gpx2-ctl set --dpi 800 --rate 2000 --dry-run
./target/release/gpx2-ctl set --switch optical
```

Install:

```bash
install -m755 target/release/gpx2-ctl ~/.local/bin/gpx2-ctl
```

## Python (fallback)

```bash
./gpx2-ctl              # GUI
./gpx2-ctl status
./gpx2-ctl set --dpi 1600 --rate 2000
```

Poll rates: 125, 250, 500, 1000, 2000, 4000, 8000 Hz.
