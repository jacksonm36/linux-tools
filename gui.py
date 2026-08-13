from __future__ import annotations

import sys

from PySide6.QtCore import QObject, Qt, QThread, Signal
from PySide6.QtGui import QColor, QPainter, QPen
from PySide6.QtWidgets import (
    QApplication,
    QButtonGroup,
    QFrame,
    QGridLayout,
    QHBoxLayout,
    QLabel,
    QMainWindow,
    QMessageBox,
    QPushButton,
    QSlider,
    QSpinBox,
    QVBoxLayout,
    QWidget,
)

from gpx2_ctl import SWITCH_MECHANICAL, SWITCH_OPTICAL, apply_onboard, snapshot


def _gui_error(exc: BaseException) -> str:
    if hasattr(exc, "args") and exc.args and isinstance(exc.args[0], dict):
        return "The mouse rejected that request. Unplug the Lightspeed receiver and retry."
    text = str(exc)
    if "FeatureCallError" in type(exc).__name__ or text.startswith("{") or "request" in text:
        return "The mouse rejected that request. Unplug the Lightspeed receiver and retry."
    return text

HZ_ORDER = [125, 250, 500, 1000, 2000, 4000, 8000]
DPI_PRESETS = [400, 800, 1600, 2400, 3200, 6400]


class Worker(QObject):
    loaded = Signal(dict)
    applied = Signal(dict)
    failed = Signal(str)
    go_load = Signal()
    go_apply = Signal(object)

    def __init__(self):
        super().__init__()
        self.go_load.connect(self.load, Qt.ConnectionType.QueuedConnection)
        self.go_apply.connect(self.apply, Qt.ConnectionType.QueuedConnection)

    def load(self):
        try:
            self.loaded.emit(snapshot())
        except Exception as exc:
            self.failed.emit(_gui_error(exc))

    def apply(self, payload: dict):
        try:
            self.applied.emit(apply_onboard(**payload))
        except Exception as exc:
            self.failed.emit(_gui_error(exc))


class Chip(QPushButton):
    def __init__(self, text: str, parent=None):
        super().__init__(text, parent)
        self.setCheckable(True)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.setMinimumHeight(36)


class BatteryPill(QWidget):
    def __init__(self, parent=None):
        super().__init__(parent)
        self._pct = 0
        self.setFixedSize(72, 22)

    def set_percent(self, pct: int):
        self._pct = max(0, min(100, int(pct)))
        self.update()

    def paintEvent(self, _event):
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        p.setPen(QPen(QColor("#3a414d"), 1.4))
        p.setBrush(QColor("#14181f"))
        p.drawRoundedRect(1, 4, 58, 14, 3, 3)
        p.setPen(Qt.PenStyle.NoPen)
        p.setBrush(QColor("#3a414d"))
        p.drawRect(59, 8, 4, 6)
        fill = max(2, int(54 * self._pct / 100))
        color = "#22c55e" if self._pct >= 50 else "#eab308" if self._pct >= 20 else "#ef4444"
        p.setBrush(QColor(color))
        p.drawRoundedRect(3, 6, fill, 10, 2, 2)
        p.setPen(QColor("#e8eaed"))
        p.drawText(self.rect().adjusted(0, 0, -10, 0), Qt.AlignmentFlag.AlignCenter, f"{self._pct}%")


class Window(QMainWindow):
    def __init__(self):
        super().__init__()
        self.setWindowTitle("Superlight 2")
        self.setMinimumSize(520, 740)
        self.resize(520, 760)
        self._rate = 2000
        self._switch = SWITCH_MECHANICAL
        self._saved_dpi = 1600
        self._saved_rate = 2000
        self._saved_switch = SWITCH_MECHANICAL
        self._busy = False

        root = QWidget()
        self.setCentralWidget(root)
        layout = QVBoxLayout(root)
        layout.setContentsMargins(28, 24, 28, 22)
        layout.setSpacing(18)

        header = QHBoxLayout()
        titles = QVBoxLayout()
        titles.setSpacing(2)
        kicker = QLabel("LIGHTSPEED")
        kicker.setObjectName("kicker")
        title = QLabel("PRO X SUPERLIGHT 2")
        title.setObjectName("title")
        self.subtitle = QLabel("Connecting…")
        self.subtitle.setObjectName("muted")
        titles.addWidget(kicker)
        titles.addWidget(title)
        titles.addWidget(self.subtitle)
        header.addLayout(titles, 1)
        batt_col = QVBoxLayout()
        batt_col.setAlignment(Qt.AlignmentFlag.AlignRight | Qt.AlignmentFlag.AlignVCenter)
        self.battery = BatteryPill()
        batt_col.addWidget(self.battery, 0, Qt.AlignmentFlag.AlignRight)
        header.addLayout(batt_col)
        layout.addLayout(header)

        dpi_card = self._card()
        dpi_head = QHBoxLayout()
        dpi_label = QLabel("Sensitivity (DPI)")
        dpi_label.setObjectName("cardTitle")
        self.dpi_value = QLabel("1600")
        self.dpi_value.setObjectName("value")
        dpi_head.addWidget(dpi_label)
        dpi_head.addStretch()
        dpi_head.addWidget(self.dpi_value)
        dpi_card.layout().addLayout(dpi_head)

        row = QHBoxLayout()
        self.slider = QSlider(Qt.Orientation.Horizontal)
        self.slider.setRange(100, 32000)
        self.slider.setSingleStep(50)
        self.slider.setPageStep(400)
        self.slider.setValue(1600)
        self.spin = QSpinBox()
        self.spin.setRange(100, 32000)
        self.spin.setSingleStep(50)
        self.spin.setValue(1600)
        self.spin.setSuffix(" DPI")
        self.spin.setFixedWidth(118)
        row.addWidget(self.slider, 1)
        row.addWidget(self.spin)
        dpi_card.layout().addLayout(row)

        presets = QGridLayout()
        presets.setHorizontalSpacing(8)
        presets.setVerticalSpacing(8)
        self.dpi_group = QButtonGroup(self)
        self.dpi_group.setExclusive(True)
        for i, dpi in enumerate(DPI_PRESETS):
            chip = Chip(str(dpi))
            self.dpi_group.addButton(chip, dpi)
            presets.addWidget(chip, i // 3, i % 3)
        dpi_card.layout().addLayout(presets)
        layout.addWidget(dpi_card)

        rate_card = self._card()
        rate_head = QHBoxLayout()
        rate_label = QLabel("Report rate")
        rate_label.setObjectName("cardTitle")
        self.rate_value = QLabel("2000 Hz")
        self.rate_value.setObjectName("value")
        rate_head.addWidget(rate_label)
        rate_head.addStretch()
        rate_head.addWidget(self.rate_value)
        rate_card.layout().addLayout(rate_head)

        grid = QGridLayout()
        grid.setHorizontalSpacing(8)
        grid.setVerticalSpacing(8)
        self.rate_group = QButtonGroup(self)
        self.rate_group.setExclusive(True)
        for i, hz in enumerate(HZ_ORDER):
            chip = Chip(f"{hz} Hz")
            self.rate_group.addButton(chip, hz)
            grid.addWidget(chip, i // 4, i % 4)
        rate_card.layout().addLayout(grid)
        hint = QLabel("Saved into onboard memory. 2–8 kHz needs the Lightspeed receiver.")
        hint.setObjectName("hint")
        hint.setWordWrap(True)
        rate_card.layout().addWidget(hint)
        layout.addWidget(rate_card)

        switch_card = self._card()
        switch_head = QHBoxLayout()
        switch_label = QLabel("LIGHTFORCE")
        switch_label.setObjectName("cardTitle")
        self.switch_value = QLabel("Mechanical")
        self.switch_value.setObjectName("value")
        switch_head.addWidget(switch_label)
        switch_head.addStretch()
        switch_head.addWidget(self.switch_value)
        switch_card.layout().addLayout(switch_head)

        switch_row = QHBoxLayout()
        switch_row.setSpacing(8)
        self.switch_group = QButtonGroup(self)
        self.switch_group.setExclusive(True)
        optical = Chip("Optical")
        mechanical = Chip("Mechanical")
        self.switch_group.addButton(optical, 1)
        self.switch_group.addButton(mechanical, 2)
        switch_row.addWidget(optical)
        switch_row.addWidget(mechanical)
        switch_card.layout().addLayout(switch_row)
        switch_hint = QLabel("Hybrid optical-mechanical switches. Optical is faster; mechanical saves battery.")
        switch_hint.setObjectName("hint")
        switch_hint.setWordWrap(True)
        switch_card.layout().addWidget(switch_hint)
        layout.addWidget(switch_card)

        layout.addStretch()

        self.apply_btn = QPushButton("Save to mouse")
        self.apply_btn.setObjectName("primary")
        self.apply_btn.setCursor(Qt.CursorShape.PointingHandCursor)
        self.apply_btn.setFixedHeight(46)
        layout.addWidget(self.apply_btn)

        self.status = QLabel("")
        self.status.setObjectName("muted")
        self.status.setAlignment(Qt.AlignmentFlag.AlignCenter)
        layout.addWidget(self.status)

        self.slider.valueChanged.connect(self._on_slider)
        self.spin.valueChanged.connect(self._on_spin)
        self.dpi_group.idClicked.connect(self._on_dpi_chip)
        self.rate_group.idClicked.connect(self._on_rate_chip)
        self.switch_group.idClicked.connect(self._on_switch_chip)
        self.apply_btn.clicked.connect(self._apply)

        self.thread = QThread(self)
        self.worker = Worker()
        self.worker.moveToThread(self.thread)
        self.worker.loaded.connect(self._on_loaded)
        self.worker.applied.connect(self._on_applied)
        self.worker.failed.connect(self._on_failed)
        self.thread.start()
        self._set_busy(True, "Reading mouse…")
        self.worker.go_load.emit()

    def _card(self) -> QFrame:
        card = QFrame()
        card.setObjectName("card")
        box = QVBoxLayout(card)
        box.setContentsMargins(20, 18, 20, 18)
        box.setSpacing(12)
        return card

    def _mark_dirty(self):
        dirty = (
            self.spin.value() != self._saved_dpi
            or self._rate != self._saved_rate
            or self._switch != self._saved_switch
        )
        self.apply_btn.setText("Save to mouse" if dirty else "Saved")
        self.apply_btn.setEnabled(dirty and not self._busy)

    def _on_slider(self, value: int):
        value = (value // 50) * 50
        if self.spin.value() != value:
            self.spin.blockSignals(True)
            self.spin.setValue(value)
            self.spin.blockSignals(False)
        if self.slider.value() != value:
            self.slider.blockSignals(True)
            self.slider.setValue(value)
            self.slider.blockSignals(False)
        self.dpi_value.setText(str(value))
        self._sync_dpi_chips(value)
        self._mark_dirty()

    def _on_spin(self, value: int):
        if self.slider.value() != value:
            self.slider.blockSignals(True)
            self.slider.setValue(value)
            self.slider.blockSignals(False)
        self.dpi_value.setText(str(value))
        self._sync_dpi_chips(value)
        self._mark_dirty()

    def _on_dpi_chip(self, dpi: int):
        self.spin.setValue(dpi)

    def _sync_dpi_chips(self, dpi: int):
        btn = self.dpi_group.button(dpi)
        for b in self.dpi_group.buttons():
            b.setChecked(b is btn)

    def _on_rate_chip(self, hz: int):
        self._rate = hz
        self.rate_value.setText(f"{hz} Hz")
        self._mark_dirty()

    def _on_switch_chip(self, switch_id: int):
        self._switch = SWITCH_OPTICAL if switch_id == 1 else SWITCH_MECHANICAL
        self.switch_value.setText("Optical" if switch_id == 1 else "Mechanical")
        self._mark_dirty()

    def _set_busy(self, busy: bool, text: str = ""):
        self._busy = busy
        self.slider.setEnabled(not busy)
        self.spin.setEnabled(not busy)
        for b in list(self.dpi_group.buttons()) + list(self.rate_group.buttons()) + list(
            self.switch_group.buttons()
        ):
            b.setEnabled(not busy)
        if text:
            self.status.setText(text)
        if not busy:
            self._mark_dirty()
        else:
            self.apply_btn.setEnabled(False)

    def _on_loaded(self, info: dict):
        self._apply_info(info)
        self._set_busy(False, "Onboard profile 1")
        batt = info.get("battery") or {}
        if batt.get("percent") is not None:
            self.battery.set_percent(batt["percent"])
        self.subtitle.setText(info.get("serial") or "Lightspeed")

    def _on_applied(self, info: dict):
        self._apply_info(info)
        sw = ((info.get("switches") or {}).get("label")) or "LIGHTFORCE"
        self._set_busy(False, f"Onboard  ·  {info['dpi']} DPI  ·  {info['rate_hz']} Hz  ·  {sw}")

    def _apply_info(self, info: dict):
        dpi = int(info["dpi"])
        hz = int(info["rate_hz"] or 1000)
        sw = (info.get("switches") or {}).get("mode") or SWITCH_MECHANICAL
        self._saved_dpi = dpi
        self._saved_rate = hz
        self._saved_switch = sw
        self.spin.blockSignals(True)
        self.slider.blockSignals(True)
        self.spin.setValue(dpi)
        self.slider.setValue(dpi)
        self.spin.blockSignals(False)
        self.slider.blockSignals(False)
        self.dpi_value.setText(str(dpi))
        self._sync_dpi_chips(dpi)
        self._rate = hz
        self.rate_value.setText(f"{hz} Hz")
        btn = self.rate_group.button(hz)
        for b in self.rate_group.buttons():
            b.setChecked(b is btn)
        self._switch = sw
        optical = sw == SWITCH_OPTICAL
        self.switch_value.setText("Optical" if optical else "Mechanical")
        opt_btn = self.switch_group.button(1)
        mech_btn = self.switch_group.button(2)
        if opt_btn:
            opt_btn.setChecked(optical)
        if mech_btn:
            mech_btn.setChecked(not optical)
        self._mark_dirty()

    def _on_failed(self, message: str):
        self._set_busy(False, "Failed")
        QMessageBox.warning(self, "Superlight 2", message)

    def _apply(self):
        if self._busy:
            return
        self._set_busy(True, "Writing onboard memory…")
        payload: dict = {}
        if int(self.spin.value()) != self._saved_dpi:
            payload["dpi"] = int(self.spin.value())
        if self._rate != self._saved_rate:
            payload["rate_hz"] = int(self._rate)
        if self._switch != self._saved_switch:
            payload["switch_mode"] = self._switch
        if not payload:
            self._set_busy(False, "Saved")
            return
        self.worker.go_apply.emit(payload)

    def closeEvent(self, event):
        self.thread.quit()
        self.thread.wait(1500)
        super().closeEvent(event)


STYLE = """
QMainWindow, QWidget {
  background: #0b0d10;
  color: #f2f4f7;
  font-size: 13px;
}
QLabel#kicker {
  color: #5eead4;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 1.6px;
}
QLabel#title {
  font-size: 22px;
  font-weight: 800;
  letter-spacing: 0.6px;
}
QLabel#muted { color: #8b939e; }
QLabel#hint { color: #6b7380; font-size: 11px; }
QLabel#cardTitle {
  color: #9aa3af;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.8px;
  text-transform: uppercase;
}
QLabel#value { font-size: 22px; font-weight: 800; color: #38bdf8; }
QFrame#card {
  background: #12151b;
  border: 1px solid #232833;
  border-radius: 16px;
}
QSlider::groove:horizontal {
  height: 3px;
  background: #2a313c;
  border-radius: 2px;
}
QSlider::sub-page:horizontal {
  background: #38bdf8;
  border-radius: 2px;
}
QSlider::handle:horizontal {
  width: 14px;
  height: 14px;
  margin: -6px 0;
  background: #e8f7ff;
  border: 2px solid #38bdf8;
  border-radius: 8px;
}
QSpinBox {
  background: #0b0d10;
  border: 1px solid #2a313c;
  border-radius: 8px;
  padding: 6px 8px;
  color: #f2f4f7;
}
QPushButton {
  background: #1a1f27;
  border: 1px solid #2c3340;
  border-radius: 10px;
  padding: 8px 10px;
  color: #c5ccd6;
}
QPushButton:hover { border-color: #38bdf8; color: #fff; }
QPushButton:checked {
  background: #0e3a56;
  border-color: #38bdf8;
  color: #e8f7ff;
  font-weight: 700;
}
QPushButton#primary {
  background: #38bdf8;
  border: none;
  color: #041018;
  font-weight: 800;
  font-size: 14px;
  border-radius: 12px;
  letter-spacing: 0.3px;
}
QPushButton#primary:hover { background: #7dd3fc; }
QPushButton#primary:disabled { background: #1a1f27; color: #5b6470; }
"""


def run_gui() -> int:
    app = QApplication(sys.argv)
    app.setApplicationName("Superlight 2")
    app.setStyleSheet(STYLE)
    win = Window()
    win.show()
    return app.exec()
