//! Dark G HUB-like window for DPI, poll rate, and LIGHTFORCE.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use eframe::egui::{
    self, Color32, CornerRadius, FontId, Frame, Key, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    TextEdit, Vec2,
};

use crate::mouse::{self, Snapshot, SWITCH_MECHANICAL, SWITCH_OPTICAL};

const BG: Color32 = Color32::from_rgb(0x0b, 0x0d, 0x10);
const CARD: Color32 = Color32::from_rgb(0x12, 0x15, 0x1b);
const CARD_BORDER: Color32 = Color32::from_rgb(0x23, 0x28, 0x33);
const TEXT: Color32 = Color32::from_rgb(0xf2, 0xf4, 0xf7);
const MUTED: Color32 = Color32::from_rgb(0x8b, 0x93, 0x9e);
const HINT: Color32 = Color32::from_rgb(0x6b, 0x73, 0x80);
const ACCENT: Color32 = Color32::from_rgb(0x38, 0xbd, 0xf8);
const KICKER: Color32 = Color32::from_rgb(0x5e, 0xea, 0xd4);
const CHIP: Color32 = Color32::from_rgb(0x1a, 0x1f, 0x27);
const CHIP_BORDER: Color32 = Color32::from_rgb(0x2c, 0x33, 0x40);
const CHIP_ON: Color32 = Color32::from_rgb(0x0e, 0x3a, 0x56);
const PRIMARY: Color32 = Color32::from_rgb(0x38, 0xbd, 0xf8);
const PRIMARY_TEXT: Color32 = Color32::from_rgb(0x04, 0x10, 0x18);

const HZ_ORDER: [u16; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];
const DPI_PRESETS: [u16; 6] = [400, 800, 1600, 2400, 3200, 6400];

enum Msg {
    Loaded(anyhow::Result<Snapshot>),
    Applied(anyhow::Result<Snapshot>),
    LocalSaved(anyhow::Result<String>),
    Restored(anyhow::Result<Snapshot>),
}

pub fn run() -> eframe::Result {
    let (tx, rx) = mpsc::channel();
    let tx_load = tx.clone();
    thread::spawn(move || {
        let _ = tx_load.send(Msg::Loaded(mouse::snapshot()));
    });

    let options = eframe::NativeOptions {
        persist_window: true,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([520.0, 820.0])
            .with_min_inner_size([480.0, 740.0])
            .with_title("Superlight 2-rust")
            .with_app_id("superlight-2-rust"),
        ..Default::default()
    };
    eframe::run_native(
        "superlight-2-rust",
        options,
        Box::new(move |cc| {
            let mut style = (*cc.egui_ctx.style()).clone();
            style.visuals.dark_mode = true;
            style.visuals.panel_fill = BG;
            style.visuals.window_fill = BG;
            style.visuals.override_text_color = Some(TEXT);
            cc.egui_ctx.set_style(style);
            Ok(Box::new(App::new(rx, tx)))
        }),
    )
}

struct App {
    rx: Receiver<Msg>,
    tx: Sender<Msg>,
    dpi: u16,
    dpi_edit: String,
    rate: u16,
    switch_optical: bool,
    saved_dpi: u16,
    saved_rate: u16,
    saved_optical: bool,
    battery: u8,
    serial: String,
    status: String,
    busy: bool,
    error: Option<String>,
    write_thread: Option<JoinHandle<()>>,
    want_close: bool,
    has_pc_save: bool,
}

impl App {
    fn new(rx: Receiver<Msg>, tx: Sender<Msg>) -> Self {
        Self {
            rx,
            tx,
            dpi: 1600,
            dpi_edit: "1600".into(),
            rate: 2000,
            switch_optical: false,
            saved_dpi: 1600,
            saved_rate: 2000,
            saved_optical: false,
            battery: 0,
            serial: "Connecting…".into(),
            status: "Reading mouse…".into(),
            busy: true,
            error: None,
            write_thread: None,
            want_close: false,
            has_pc_save: crate::backup::user_exists(),
        }
    }

    fn join_write_thread(&mut self) {
        if let Some(handle) = self.write_thread.take() {
            let _ = handle.join();
        }
    }

    fn dirty(&self) -> bool {
        self.dpi != self.saved_dpi || self.rate != self.saved_rate || self.switch_optical != self.saved_optical
    }

    fn apply_snapshot(&mut self, info: Snapshot) {
        self.dpi = info.dpi;
        self.dpi_edit = info.dpi.to_string();
        self.rate = info.rate_hz.unwrap_or(1000);
        self.switch_optical = info
            .switches
            .as_ref()
            .map(|s| s.mode == SWITCH_OPTICAL)
            .unwrap_or(false);
        self.saved_dpi = self.dpi;
        self.saved_rate = self.rate;
        self.saved_optical = self.switch_optical;
        self.battery = info.battery.map(|b| b.percent).unwrap_or(0);
        self.serial = info.serial;
    }

    fn pump(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Loaded(Ok(info)) => {
                    self.apply_snapshot(info);
                    self.busy = false;
                    self.status = "Onboard profile 1".into();
                }
                Msg::Applied(Ok(info)) => {
                    self.join_write_thread();
                    self.apply_snapshot(info);
                    self.busy = false;
                    let sw = if self.switch_optical { "Optical" } else { "Mechanical" };
                    self.status = format!("Onboard  ·  {} DPI  ·  {} Hz  ·  {sw}", self.dpi, self.rate);
                }
                Msg::Loaded(Err(e)) => {
                    self.busy = false;
                    self.status = "Failed".into();
                    self.error = Some(e.to_string());
                }
                Msg::Applied(Err(e)) => {
                    self.join_write_thread();
                    self.busy = false;
                    self.status = "Failed".into();
                    self.error = Some(e.to_string());
                }
                Msg::LocalSaved(Ok(path)) => {
                    self.join_write_thread();
                    self.busy = false;
                    self.has_pc_save = true;
                    self.status = format!("Saved on this PC  ·  {path}");
                }
                Msg::LocalSaved(Err(e)) => {
                    self.join_write_thread();
                    self.busy = false;
                    self.status = "Failed".into();
                    self.error = Some(e.to_string());
                }
                Msg::Restored(Ok(info)) => {
                    self.join_write_thread();
                    self.apply_snapshot(info);
                    self.busy = false;
                    let sw = if self.switch_optical { "Optical" } else { "Mechanical" };
                    self.status = format!("Restored from this PC  ·  {} DPI  ·  {} Hz  ·  {sw}", self.dpi, self.rate);
                }
                Msg::Restored(Err(e)) => {
                    self.join_write_thread();
                    self.busy = false;
                    self.status = "Failed".into();
                    self.error = Some(e.to_string());
                }
            }
        }
    }

    fn save(&mut self) {
        if self.busy || !self.dirty() {
            return;
        }
        let dpi = (self.dpi != self.saved_dpi).then_some(self.dpi);
        let rate = (self.rate != self.saved_rate).then_some(self.rate);
        let switch = if self.switch_optical != self.saved_optical {
            Some(if self.switch_optical {
                SWITCH_OPTICAL
            } else {
                SWITCH_MECHANICAL
            })
        } else {
            None
        };
        self.busy = true;
        self.status = "Writing onboard memory…".into();
        let tx = self.tx.clone();
        self.write_thread = Some(thread::spawn(move || {
            let _ = tx.send(Msg::Applied(mouse::apply_onboard(dpi, rate, switch)));
        }));
    }

    fn save_on_pc(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.status = "Saving on this PC…".into();
        let tx = self.tx.clone();
        self.write_thread = Some(thread::spawn(move || {
            let result = mouse::save_user_backup().map(|p| p.display().to_string());
            let _ = tx.send(Msg::LocalSaved(result));
        }));
    }

    fn load_from_pc(&mut self) {
        if self.busy || !self.has_pc_save {
            return;
        }
        self.busy = true;
        self.status = "Restoring from this PC…".into();
        let tx = self.tx.clone();
        self.write_thread = Some(thread::spawn(move || {
            let _ = tx.send(Msg::Restored(mouse::restore_backup()));
        }));
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pump();
        if self.busy {
            ctx.request_repaint();
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.write_thread.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.want_close = true;
            self.status = "Finishing flash write…".into();
        }
        if self.want_close && self.write_thread.is_none() && !self.busy {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin::same(28)))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(18.0);
                header(ui, &self.serial, self.battery);
                dpi_card(ui, &mut self.dpi, &mut self.dpi_edit, self.busy);
                rate_card(ui, &mut self.rate, self.busy);
                switch_card(ui, &mut self.switch_optical, self.busy);
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    ui.label(RichText::new(&self.status).color(MUTED).size(13.0));
                    ui.add_space(8.0);
                    let label = if self.dirty() { "Save to mouse" } else { "Saved" };
                    let enabled = self.dirty() && !self.busy;
                    if primary_button(ui, label, enabled).clicked() {
                        self.save();
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let half = (ui.available_width() - 8.0) / 2.0;
                        if secondary_button(ui, "Save on this PC", !self.busy, half).clicked() {
                            self.save_on_pc();
                        }
                        if secondary_button(ui, "Load from this PC", !self.busy && self.has_pc_save, half).clicked()
                        {
                            self.load_from_pc();
                        }
                    });
                });
            });

        if let Some(message) = self.error.clone() {
            egui::Modal::new(egui::Id::new("err")).show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(RichText::new("Superlight 2-rust").strong().size(16.0));
                ui.add_space(8.0);
                ui.label(message);
                ui.add_space(12.0);
                if ui.button("OK").clicked() {
                    self.error = None;
                }
            });
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.join_write_thread();
    }
}

fn header(ui: &mut egui::Ui, serial: &str, battery: u8) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new("LIGHTSPEED")
                    .color(KICKER)
                    .size(11.0)
                    .strong(),
            );
            ui.label(
                RichText::new("PRO X SUPERLIGHT 2")
                    .color(TEXT)
                    .size(22.0)
                    .strong(),
            );
            ui.label(RichText::new(serial).color(MUTED).size(13.0));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            battery_pill(ui, battery);
        });
    });
}

fn card() -> Frame {
    Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, CARD_BORDER))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::symmetric(20, 18))
}

fn card_title(ui: &mut egui::Ui, title: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .color(Color32::from_rgb(0x9a, 0xa3, 0xaf))
                .size(11.0)
                .strong(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).color(ACCENT).size(22.0).strong());
        });
    });
}

fn dpi_card(ui: &mut egui::Ui, dpi: &mut u16, dpi_edit: &mut String, busy: bool) {
    card().show(ui, |ui| {
        if busy {
            ui.disable();
        }
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 12.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("SENSITIVITY (DPI)")
                    .color(Color32::from_rgb(0x9a, 0xa3, 0xaf))
                    .size(11.0)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("DPI").color(MUTED).size(12.0));
                ui.add_space(6.0);
                dpi_text_box(ui, dpi, dpi_edit);
            });
        });
        let mut v = *dpi as f32;
        ui.spacing_mut().slider_width = ui.available_width();
        if ui
            .add(egui::Slider::new(&mut v, 100.0..=32000.0).show_value(false))
            .changed()
        {
            *dpi = ((v as u16) / 50) * 50;
            *dpi_edit = dpi.to_string();
        }
        egui::Grid::new("dpi_chips").spacing([8.0, 8.0]).show(ui, |ui| {
            for (i, preset) in DPI_PRESETS.iter().enumerate() {
                if chip(ui, &preset.to_string(), *dpi == *preset).clicked() {
                    *dpi = *preset;
                    *dpi_edit = dpi.to_string();
                }
                if i % 3 == 2 {
                    ui.end_row();
                }
            }
        });
    });
}

fn dpi_text_box(ui: &mut egui::Ui, dpi: &mut u16, dpi_edit: &mut String) {
    let id = ui.id().with("dpi_typed");
    let focused = ui.memory(|m| m.has_focus(id));
    if !focused {
        *dpi_edit = dpi.to_string();
    }

    let output = TextEdit::singleline(dpi_edit)
        .id(id)
        .desired_width(96.0)
        .font(FontId::proportional(20.0))
        .horizontal_align(egui::Align::RIGHT)
        .text_color(ACCENT)
        .margin(Margin::symmetric(10, 6))
        .show(ui);
    let enter = output.response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if output.response.lost_focus() || enter {
        if let Ok(parsed) = dpi_edit.trim().parse::<u32>() {
            *dpi = parsed.clamp(50, 32_000) as u16;
        }
        *dpi_edit = dpi.to_string();
        if enter {
            output.response.surrender_focus();
        }
    }
}

fn rate_card(ui: &mut egui::Ui, rate: &mut u16, busy: bool) {
    card().show(ui, |ui| {
        if busy {
            ui.disable();
        }
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 12.0);
        card_title(ui, "REPORT RATE", &format!("{rate} Hz"));
        egui::Grid::new("rate_chips").spacing([8.0, 8.0]).show(ui, |ui| {
            for (i, hz) in HZ_ORDER.iter().enumerate() {
                if chip(ui, &format!("{hz} Hz"), *rate == *hz).clicked() {
                    *rate = *hz;
                }
                if i % 4 == 3 {
                    ui.end_row();
                }
            }
        });
        ui.label(
            RichText::new("Saved into onboard memory. 2–8 kHz needs the Lightspeed receiver.")
                .color(HINT)
                .size(11.0),
        );
    });
}

fn switch_card(ui: &mut egui::Ui, optical: &mut bool, busy: bool) {
    card().show(ui, |ui| {
        if busy {
            ui.disable();
        }
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 12.0);
        card_title(ui, "LIGHTFORCE", if *optical { "Optical" } else { "Mechanical" });
        ui.horizontal(|ui| {
            if chip(ui, "Optical", *optical).clicked() {
                *optical = true;
            }
            if chip(ui, "Mechanical", !*optical).clicked() {
                *optical = false;
            }
        });
        ui.label(
            RichText::new("Hybrid optical-mechanical switches. Optical is faster; mechanical saves battery.")
                .color(HINT)
                .size(11.0),
        );
    });
}

fn chip(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let fill = if selected { CHIP_ON } else { CHIP };
    let stroke = if selected { ACCENT } else { CHIP_BORDER };
    let text = if selected { Color32::from_rgb(0xe8, 0xf7, 0xff) } else { Color32::from_rgb(0xc5, 0xcc, 0xd6) };
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().min(140.0).max(88.0), 36.0),
        Sense::click(),
    );
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            CornerRadius::same(10),
            fill,
            Stroke::new(1.0_f32, stroke),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            FontId::proportional(if selected { 13.5 } else { 13.0 }),
            text,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn primary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let fill = if enabled { PRIMARY } else { CHIP };
    let text = if enabled { PRIMARY_TEXT } else { Color32::from_rgb(0x5b, 0x64, 0x70) };
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), sense);
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            CornerRadius::same(12),
            fill,
            Stroke::NONE,
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            FontId::proportional(14.0),
            text,
        );
    }
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn secondary_button(ui: &mut egui::Ui, label: &str, enabled: bool, width: f32) -> egui::Response {
    let fill = CHIP;
    let stroke = if enabled { CHIP_BORDER } else { Color32::from_rgb(0x1a, 0x1f, 0x27) };
    let text = if enabled {
        Color32::from_rgb(0xc5, 0xcc, 0xd6)
    } else {
        Color32::from_rgb(0x5b, 0x64, 0x70)
    };
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(80.0), 40.0), sense);
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            CornerRadius::same(10),
            fill,
            Stroke::new(1.0_f32, stroke),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            FontId::proportional(13.0),
            text,
        );
    }
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn battery_pill(ui: &mut egui::Ui, pct: u8) {
    let size = Vec2::new(72.0, 22.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    let body = Rect::from_min_size(rect.min + Vec2::new(1.0, 4.0), Vec2::new(58.0, 14.0));
    painter.rect(
        body,
        CornerRadius::same(3),
        Color32::from_rgb(0x14, 0x18, 0x1f),
        Stroke::new(1.4_f32, Color32::from_rgb(0x3a, 0x41, 0x4d)),
        StrokeKind::Inside,
    );
    painter.rect_filled(
        Rect::from_min_size(rect.min + Vec2::new(59.0, 8.0), Vec2::new(4.0, 6.0)),
        CornerRadius::ZERO,
        Color32::from_rgb(0x3a, 0x41, 0x4d),
    );
    let fill_w = (54.0 * (pct as f32 / 100.0)).max(2.0);
    let color = if pct >= 50 {
        Color32::from_rgb(0x22, 0xc5, 0x5e)
    } else if pct >= 20 {
        Color32::from_rgb(0xea, 0xb3, 0x08)
    } else {
        Color32::from_rgb(0xef, 0x44, 0x44)
    };
    painter.rect_filled(
        Rect::from_min_size(body.min + Vec2::new(2.0, 2.0), Vec2::new(fill_w, 10.0)),
        CornerRadius::same(2),
        color,
    );
    painter.text(
        Pos2::new(rect.center().x - 5.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        format!("{pct}%"),
        FontId::proportional(11.0),
        TEXT,
    );
}
