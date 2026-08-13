#!/usr/bin/env python3
"""Logitech PRO X 2 / Superlight 2 onboard DPI + poll-rate control."""

from __future__ import annotations

import argparse
import struct
import sys

from logitech_receiver import base
from logitech_receiver import receiver
from logitech_receiver.common import crc16
from logitech_receiver.hidpp20 import OnboardProfiles
from logitech_receiver.hidpp20_constants import SupportedFeature as F

WPID = "40A9"

RATE_INDEX_TO_HZ = {
    0: 125,
    1: 250,
    2: 500,
    3: 1000,
    4: 2000,
    5: 4000,
    6: 8000,
}
HZ_TO_RATE_INDEX = {hz: idx for idx, hz in RATE_INDEX_TO_HZ.items()}
RATE_LABELS = {
    125: "125 Hz",
    250: "250 Hz",
    500: "500 Hz",
    1000: "1000 Hz",
    2000: "2000 Hz",
    4000: "4000 Hz",
    8000: "8000 Hz",
}

SWITCH_OPTICAL = "optical"
SWITCH_MECHANICAL = "mechanical"
SWITCH_LABELS = {
    SWITCH_OPTICAL: "Optical",
    SWITCH_MECHANICAL: "Mechanical",
}


class DeviceError(RuntimeError):
    pass


def _friendly_hid_error(prefix: str, exc: BaseException) -> str:
    name = type(exc).__name__
    if "FeatureCallError" in name or "error" in str(exc).lower():
        return f"{prefix}. Unplug the Lightspeed receiver and retry."
    return f"{prefix}: {exc}"


def open_mouse():
    for info in base.receivers():
        try:
            r = receiver.create_receiver(base, info)
        except OSError:
            continue
        if not r:
            continue
        for dev in r:
            if not dev:
                continue
            if (dev.wpid or "").upper() == WPID or "PRO X 2" in (dev.name or ""):
                if not dev.ping():
                    raise DeviceError("PRO X 2 is offline. Move the mouse and retry.")
                return r, dev
    raise DeviceError("No PRO X 2 found. Plug in the Lightspeed receiver.")


def hexdump(data: bytes, width: int = 16) -> str:
    lines = []
    for i in range(0, len(data), width):
        chunk = data[i : i + width]
        hext = " ".join(f"{b:02x}" for b in chunk)
        ascii_ = "".join(chr(b) if 32 <= b < 127 else "." for b in chunk)
        lines.append(f"{i:04x}  {hext:<{width * 3}}  {ascii_}")
    return "\n".join(lines)


def read_dpi(dev) -> dict:
    reply = dev.feature_request(F.EXTENDED_ADJUSTABLE_DPI, 0x50, 0x00)
    if not reply:
        raise DeviceError("DPI read failed (feature 0x2202).")
    x = struct.unpack(">H", reply[1:3])[0] or struct.unpack(">H", reply[3:5])[0]
    y = struct.unpack(">H", reply[5:7])[0] or struct.unpack(">H", reply[7:9])[0]
    lod = reply[9]
    lod_name = {0: "LOW", 1: "MEDIUM", 2: "HIGH"}.get(lod, str(lod))
    return {"x": x, "y": y, "lod": lod, "lod_name": lod_name}


def write_dpi_host(dev, dpi: int, lod: int | None = None) -> None:
    current = read_dpi(dev)
    lod_val = current["lod"] if lod is None else lod
    payload = b"\x00" + struct.pack(">HH", dpi, dpi) + bytes([lod_val])
    if dev.feature_request(F.EXTENDED_ADJUSTABLE_DPI, 0x60, payload) is None:
        raise DeviceError("DPI write failed.")


def onboard_info(dev) -> dict:
    info = dev.feature_request(F.ONBOARD_PROFILES, 0x00)
    mode = dev.feature_request(F.ONBOARD_PROFILES, 0x20)
    active = dev.feature_request(F.ONBOARD_PROFILES, 0x40)
    if not info:
        raise DeviceError("Onboard profiles feature not available.")
    memory, profile_fmt, macro = info[0], info[1], info[2]
    count, oob, buttons, sectors, size, shift = struct.unpack("!BBBBHB", info[3:10])
    headers = OnboardProfiles.get_profile_headers(dev)
    return {
        "memory": memory,
        "profile_fmt": profile_fmt,
        "macro": macro,
        "count": count,
        "buttons": buttons,
        "sectors": sectors,
        "size": size,
        "mode": mode[0] if mode else None,
        "active": active[:2] if active else None,
        "headers": headers,
    }


def set_onboard_enabled(dev, enabled: bool, profile: int = 1) -> None:
    if enabled:
        dev.feature_request(F.ONBOARD_PROFILES, 0x10, b"\x01")
        dev.feature_request(F.ONBOARD_PROFILES, 0x30, struct.pack(">H", profile))
    else:
        dev.feature_request(F.ONBOARD_PROFILES, 0x10, b"\x02")


def sector_crc_ok(sector: bytes) -> bool:
    if len(sector) < 3:
        return False
    return crc16(sector[:-2]) == int.from_bytes(sector[-2:], "big")


def parse_format7_slots(body: bytes) -> dict:
    """GPX Superlight 2 format 7 header (libratbag GPXSL2 layout).

    [0] wireless report-rate index, [1] wired rate, [2] default DPI index,
    [3] shift DPI index, then five {x_le, y_le, lod} stages at offset 4.
    """
    if len(body) < 29:
        raise DeviceError("Onboard profile is too short.")
    slots = []
    for i in range(5):
        off = 4 + i * 5
        x, y = struct.unpack_from("<HH", body, off)
        slots.append({"offset": off, "x": x, "y": y, "lod": body[off + 4]})
    return {
        "rate": body[0],
        "wired_rate": body[1],
        "default_slot": body[2],
        "slots": slots,
    }


def patch_onboard_sector(sector: bytes, dpi: int | None = None, rate_index: int | None = None) -> bytes:
    if not sector_crc_ok(sector):
        raise DeviceError("Onboard profile CRC is invalid. Refusing to write.")
    body = bytearray(sector[:-2])
    parsed = parse_format7_slots(body)
    if rate_index is not None:
        if rate_index not in RATE_INDEX_TO_HZ:
            raise DeviceError(f"Unsupported rate index {rate_index}")
        body[0] = rate_index
    if dpi is not None:
        if dpi < 50 or dpi > 32000:
            raise DeviceError("DPI out of range.")
        idx = parsed["default_slot"]
        slot = parsed["slots"][idx] if 0 <= idx < len(parsed["slots"]) else None
        if slot is None or slot["x"] == 0:
            slot = next((s for s in parsed["slots"] if s["x"]), None)
        if slot is None:
            raise DeviceError("No usable DPI slot in onboard profile.")
        struct.pack_into("<HH", body, slot["offset"], dpi, dpi)
    crc = crc16(bytes(body))
    patched = bytes(body) + crc.to_bytes(2, "big")
    if not sector_crc_ok(patched):
        raise DeviceError("Failed to compute a valid profile CRC.")
    return patched


SWITCH_STATUS1_BIT = 0x02  # MODE STATUS v2/v3: set = mechanical/hybrid, clear = optical


def read_switch_mode(dev) -> dict | None:
    """LIGHTFORCE actuation mode via MODE STATUS (0x8090) status1 bit 1."""
    try:
        status = dev.feature_request(F.MODE_STATUS, 0x00)
    except Exception:
        return None
    if not status:
        return None
    status1 = status[1] if len(status) > 1 else 0
    mechanical = bool(status1 & SWITCH_STATUS1_BIT)
    mode = SWITCH_MECHANICAL if mechanical else SWITCH_OPTICAL
    return {
        "hardware": "LIGHTFORCE",
        "mode": mode,
        "label": SWITCH_LABELS[mode],
        "status0": status[0],
        "status1": status1,
    }


def write_switch_mode(dev, mode: str) -> None:
    if mode not in SWITCH_LABELS:
        raise DeviceError(f"Unknown switch mode {mode!r}")
    # Superlight 2 rejects the v1 PERFORMANCE bit. Optical/mechanical is
    # status1 bit 1; the changed-mask must touch only that bit.
    status1 = SWITCH_STATUS1_BIT if mode == SWITCH_MECHANICAL else 0x00
    payload = bytes([0x00, status1, 0x00, SWITCH_STATUS1_BIT]).ljust(16, b"\x00")
    try:
        reply = dev.feature_request(F.MODE_STATUS, 0x10, payload)
    except Exception as exc:
        raise DeviceError(_friendly_hid_error("Switch mode write failed", exc)) from exc
    if reply is None:
        raise DeviceError("Switch mode write failed.")
    after = read_switch_mode(dev)
    if after and after["mode"] != mode:
        raise DeviceError(
            f"Switch mode did not stick (wanted {mode}, mouse reports {after['mode']})."
        )


def read_battery(dev) -> dict | None:
    try:
        report = dev.feature_request(F.UNIFIED_BATTERY, 0x10)
    except Exception:
        return None
    if not report:
        return None
    return {"percent": report[0], "status": report[2] if len(report) > 2 else None}


def snapshot() -> dict:
    _r, dev = open_mouse()
    dpi = read_dpi(dev)
    ob = onboard_info(dev)
    sector_id = ob["headers"][0][0] if ob["headers"] else 1
    data = OnboardProfiles.read_sector(dev, sector_id, ob["size"])
    if not sector_crc_ok(data):
        raise DeviceError("Onboard profile CRC is invalid. Replug the mouse and retry.")
    parsed = parse_format7_slots(data[:-2])
    batt = read_battery(dev)
    switches = read_switch_mode(dev)
    return {
        "name": dev.name,
        "wpid": dev.wpid,
        "serial": dev.serial,
        "dpi": dpi["x"],
        "dpi_y": dpi["y"],
        "lod": dpi["lod_name"],
        "mode": {1: "onboard", 2: "host"}.get(ob["mode"], str(ob["mode"])),
        "profile_fmt": ob["profile_fmt"],
        "rate_index": parsed["rate"],
        "rate_hz": RATE_INDEX_TO_HZ.get(parsed["rate"]),
        "default_slot": parsed["default_slot"],
        "slots": parsed["slots"],
        "sector_id": sector_id,
        "sector_size": ob["size"],
        "battery": batt,
        "switches": switches,
        "sector": data,
    }


def apply_onboard(
    dpi: int | None = None,
    rate_hz: int | None = None,
    switch_mode: str | None = None,
) -> dict:
    if dpi is None and rate_hz is None and switch_mode is None:
        raise DeviceError("Nothing to change.")
    rate_index = None
    if rate_hz is not None:
        if rate_hz not in HZ_TO_RATE_INDEX:
            raise DeviceError(f"Unsupported poll rate {rate_hz} Hz")
        rate_index = HZ_TO_RATE_INDEX[rate_hz]
    _r, dev = open_mouse()
    if switch_mode is not None:
        write_switch_mode(dev, switch_mode)
    if dpi is not None or rate_hz is not None:
        ob = onboard_info(dev)
        if ob["mode"] != 1:
            set_onboard_enabled(dev, True, 1)
        sector_id = ob["headers"][0][0] if ob["headers"] else 1
        data = OnboardProfiles.read_sector(dev, sector_id, ob["size"])
        patched = patch_onboard_sector(data, dpi=dpi, rate_index=rate_index)
        OnboardProfiles.write_sector(dev, sector_id, patched)
        check = OnboardProfiles.read_sector(dev, sector_id, ob["size"])
        if not sector_crc_ok(check):
            raise DeviceError("Onboard write readback CRC failed. Replug the mouse.")
        set_onboard_enabled(dev, True, 1)
    return snapshot()


def cmd_status(_args) -> int:
    info = snapshot()
    batt = info["battery"]
    batt_s = f"{batt['percent']}%" if batt else "?"
    print(f"device:     {info['name']}  {info['wpid']}  {info['serial']}")
    print(f"battery:    {batt_s}")
    print(f"dpi:        {info['dpi']} x {info['dpi_y']}  lod={info['lod']}")
    print(f"poll:       {info['rate_hz']} Hz  (onboard byte0={info['rate_index']})")
    sw = info.get("switches") or {}
    if sw:
        print(f"switches:   {sw.get('hardware')}  {sw.get('label')}  (0x8090 {sw.get('status0'):02x} {sw.get('status1'):02x})")
    print(f"mode:       {info['mode']}  format={info['profile_fmt']}")
    return 0


def cmd_dump(args) -> int:
    info = snapshot()
    print(f"sector {info['sector_id']}  poll={info['rate_hz']} Hz  dpi={info['dpi']}")
    for i, slot in enumerate(info["slots"]):
        mark = "  <- active" if i == info["default_slot"] else ""
        print(f"  slot {i + 1}  {slot['x']} x {slot['y']}{mark}")
    print()
    print(hexdump(info["sector"]))
    if args.out:
        open(args.out, "wb").write(info["sector"])
        print(f"\nwrote {args.out}")
    return 0


def cmd_set(args) -> int:
    if args.dry_run:
        info = snapshot()
        rate_index = HZ_TO_RATE_INDEX.get(args.rate) if args.rate else None
        patched = patch_onboard_sector(info["sector"], dpi=args.dpi, rate_index=rate_index)
        print("dry-run CRC", patched[-2:].hex())
        print(hexdump(patched[:32]))
        return 0
    after = apply_onboard(dpi=args.dpi, rate_hz=args.rate, switch_mode=args.switch)
    sw = (after.get("switches") or {}).get("label")
    extra = f"  switches={sw}" if sw else ""
    print(f"applied  dpi={after['dpi']}  poll={after['rate_hz']} Hz  mode={after['mode']}{extra}")
    return 0


def cmd_profile(args) -> int:
    _r, dev = open_mouse()
    set_onboard_enabled(dev, args.mode == "onboard")
    print(f"device_mode: {args.mode}")
    return 0


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(description="PRO X 2 / Superlight 2 onboard DPI + poll rate")
    sub = p.add_subparsers(dest="cmd", required=True)

    sub.add_parser("status")
    sub.add_parser("gui")

    d = sub.add_parser("dump")
    d.add_argument("--sector", type=int, default=None)
    d.add_argument("-o", "--out")

    s = sub.add_parser("set", help="write onboard DPI and/or poll rate")
    s.add_argument("--dpi", type=int)
    s.add_argument("--rate", type=int, choices=sorted(HZ_TO_RATE_INDEX), help="Hz: 125-8000")
    s.add_argument("--switch", choices=[SWITCH_OPTICAL, SWITCH_MECHANICAL], help="LIGHTFORCE actuation")
    s.add_argument("--dry-run", action="store_true")

    pr = sub.add_parser("profile")
    pr.add_argument("mode", choices=["host", "onboard"])

    args = p.parse_args(argv)
    try:
        if args.cmd == "status":
            return cmd_status(args)
        if args.cmd == "dump":
            return cmd_dump(args)
        if args.cmd == "set":
            return cmd_set(args)
        if args.cmd == "profile":
            return cmd_profile(args)
        if args.cmd == "gui":
            from gui import run_gui

            return run_gui()
    except DeviceError as exc:
        print(exc, file=sys.stderr)
        return 1
    return 2


if __name__ == "__main__":
    sys.exit(main())
