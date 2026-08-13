# Superlight 2 (Python)

Linux GUI + CLI for the Logitech G Pro X Superlight 2. Writes **DPI**, **poll rate**, and **LIGHTFORCE** into onboard profile 1 (the same memory G HUB uses).

Needs Solaar’s `logitech_receiver` and PySide6.

```bash
./gpx2-ctl              # GUI
./gpx2-ctl status
./gpx2-ctl set --dpi 1600 --rate 2000
./gpx2-ctl set --rate 4000
./gpx2-ctl set --switch optical
```

Poll rates: 125, 250, 500, 1000, 2000, 4000, 8000 Hz.
