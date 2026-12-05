// SPDX-License-Identifier: GPL-2.0-or-later

use crate::keymap::pc98_label_by_scan;
use eframe::egui::{self, Color32, RichText, Sense, Vec2};
use qutebee_core::sync_state::{EmuInputEvent, EmuInputKind};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

const SOFT_KBD_VIEWPORT_ID: &str = "qutebee_software_keyboard";
const SOFT_KBD_TITLE: &str = "QuteBee — PC-9801 Software Keyboard";
const SOFT_KBD_SIZE: [f32; 2] = [900.0, 295.0];
const SOFT_KBD_MIN_SIZE: [f32; 2] = [680.0, 235.0];
const MIN_KEY_HOLD_MS: u64 = 60;

const SCAN_SHIFT: u8 = 0x70;
const SCAN_CAPS: u8 = 0x71;
const SCAN_KANA: u8 = 0x72;
const SCAN_GRPH: u8 = 0x73;
const SCAN_CTRL: u8 = 0x74;

const KEY_UNIT: f32 = 34.0;
const KEY_HEIGHT: f32 = 30.0;
const KEY_GAP: f32 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModifierHoldState {
    Off,
    OneShot,
    Locked,
}

#[derive(Debug, Clone, Copy)]
enum KeyCapKind {
    Normal,
    Modifier,
    LockToggle,
}

#[derive(Debug, Clone, Copy)]
struct KeyCap {
    label: &'static str,
    scan_code: u8,
    width_units: f32,
    kind: KeyCapKind,
}

impl KeyCap {
    const fn normal(label: &'static str, scan_code: u8, width_units: f32) -> Self {
        Self {
            label,
            scan_code,
            width_units,
            kind: KeyCapKind::Normal,
        }
    }

    const fn modifier(label: &'static str, scan_code: u8, width_units: f32) -> Self {
        Self {
            label,
            scan_code,
            width_units,
            kind: KeyCapKind::Modifier,
        }
    }

    const fn lock(label: &'static str, scan_code: u8, width_units: f32) -> Self {
        Self {
            label,
            scan_code,
            width_units,
            kind: KeyCapKind::LockToggle,
        }
    }
}

pub struct SoftKeyboardState {
    open: bool,
    /// When false (default), clicking SHIFT/CTRL/GRPH enters OneShot -> Locked -> Off.
    /// When true, clicking toggles Locked <-> Off directly.
    modifier_lock_mode: bool,
    /// When true, left-clicking any normal key toggles hold-lock (useful for HELP + Reset).
    hold_normal_mode: bool,
    /// Currently mouse-pressed normal key: `(scan_code, pressed_at_ms)`.
    pointer_held: Option<(u8, u64)>,
    /// Deferred Break releases to guarantee `MIN_KEY_HOLD_MS` pulse width on quick clicks.
    pending_releases: Vec<(u8, u64)>,
    /// Explicitly locked normal keys (via right-click or Hold Mode).
    locked_normal_keys: BTreeSet<u8>,
    /// SHIFT / GRPH / CTRL states.
    modifiers: BTreeMap<u8, ModifierHoldState>,
    /// Hardware-style toggle locks: CAPS (0x71) and KANA (0x72).
    caps_locked: bool,
    kana_locked: bool,
}

impl Default for SoftKeyboardState {
    fn default() -> Self {
        Self::new()
    }
}

impl SoftKeyboardState {
    pub fn new() -> Self {
        let mut modifiers = BTreeMap::new();
        modifiers.insert(SCAN_SHIFT, ModifierHoldState::Off);
        modifiers.insert(SCAN_GRPH, ModifierHoldState::Off);
        modifiers.insert(SCAN_CTRL, ModifierHoldState::Off);
        Self {
            open: false,
            modifier_lock_mode: false,
            hold_normal_mode: false,
            pointer_held: None,
            pending_releases: Vec::new(),
            locked_normal_keys: BTreeSet::new(),
            modifiers,
            caps_locked: false,
            kana_locked: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn toggle_open(&mut self, now_ms: u64) -> Vec<EmuInputEvent> {
        if self.open {
            self.close_and_release(now_ms)
        } else {
            self.open = true;
            Vec::new()
        }
    }

    /// Closes the software keyboard and releases all transient/held keys so nothing stays stuck.
    pub fn close_and_release(&mut self, now_ms: u64) -> Vec<EmuInputEvent> {
        self.open = false;
        self.release_all(now_ms, false)
    }

    /// Clears transient pointer/one-shot states and returns the PC-98 make scan codes
    /// of explicitly locked keys to re-apply atomically right after `machine.reset()`.
    pub fn locked_scan_codes_for_reset(&mut self) -> Vec<u8> {
        self.pointer_held = None;
        self.pending_releases.clear();
        let mut codes = Vec::new();
        for (&code, state) in &mut self.modifiers {
            if *state == ModifierHoldState::Locked {
                codes.push(code);
            } else {
                *state = ModifierHoldState::Off;
            }
        }
        if self.caps_locked {
            codes.push(SCAN_CAPS);
        }
        if self.kana_locked {
            codes.push(SCAN_KANA);
        }
        for &code in &self.locked_normal_keys {
            codes.push(code);
        }
        codes
    }

    /// Flushes any deferred minimum-hold key releases whose deadline has elapsed.
    pub fn poll_pending_releases(
        &mut self,
        now_ms: u64,
        ctx: Option<&egui::Context>,
    ) -> Vec<EmuInputEvent> {
        let mut events = Vec::new();
        let mut released_normal = false;
        let mut remaining = Vec::new();

        for (code, release_at) in std::mem::take(&mut self.pending_releases) {
            if now_ms >= release_at {
                if !self.locked_normal_keys.contains(&code)
                    && self.pointer_held.map(|(c, _)| c) != Some(code)
                {
                    events.push(make_key_event(code, false, now_ms));
                    released_normal = true;
                }
            } else {
                remaining.push((code, release_at));
            }
        }
        self.pending_releases = remaining;

        if released_normal {
            self.release_oneshot_modifiers(now_ms, &mut events);
        }

        if let Some(c) = ctx {
            if !self.pending_releases.is_empty() {
                c.request_repaint_after(Duration::from_millis(16));
            }
        }
        events
    }

    /// Renders the Software Keyboard in an independent native viewport (or embedded window fallback)
    /// and returns any generated PC-98 key events for this frame.
    pub fn draw(&mut self, ctx: &egui::Context, now_ms: u64) -> Vec<EmuInputEvent> {
        let mut events = self.poll_pending_releases(now_ms, Some(ctx));
        if !self.open {
            return events;
        }

        let mut close_requested = false;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of(SOFT_KBD_VIEWPORT_ID),
            egui::ViewportBuilder::default()
                .with_title(SOFT_KBD_TITLE)
                .with_inner_size(SOFT_KBD_SIZE)
                .with_min_inner_size(SOFT_KBD_MIN_SIZE),
            |ui, class| {
                if class == egui::ViewportClass::EmbeddedWindow {
                    let mut open = self.open;
                    egui::Window::new("PC-9801 Software Keyboard")
                        .open(&mut open)
                        .default_size(SOFT_KBD_SIZE)
                        .resizable(true)
                        .collapsible(false)
                        .show(ui.ctx(), |ui| {
                            self.draw_contents(ui, now_ms, &mut events);
                        });
                    if !open {
                        close_requested = true;
                    }
                } else {
                    if ui.ctx().input(|i| i.viewport().close_requested()) {
                        close_requested = true;
                    }
                    egui::CentralPanel::default().show(ui, |ui| {
                        self.draw_contents(ui, now_ms, &mut events);
                    });
                }
            },
        );

        if close_requested {
            events.extend(self.close_and_release(now_ms));
        }
        if !self.pending_releases.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        events
    }

    fn draw_contents(&mut self, ui: &mut egui::Ui, now_ms: u64, events: &mut Vec<EmuInputEvent>) {
        let primary_down = ui.ctx().input(|i| i.pointer.primary_down());

        // Top control toolbar
        ui.horizontal_wrapped(|ui| {
            ui.label("Modifiers:");
            ui.selectable_value(&mut self.modifier_lock_mode, false, "One-Shot");
            ui.selectable_value(&mut self.modifier_lock_mode, true, "Lock");
            ui.separator();
            ui.checkbox(&mut self.hold_normal_mode, "Hold Mode")
                .on_hover_text(
                    "When enabled, clicking any key toggles hold-lock \
                     (you can also right-click any key anytime, e.g. HELP + Reset).",
                );
            ui.separator();
            if ui.button("Release All").clicked() {
                events.extend(self.release_all(now_ms, true));
            }
            ui.separator();
            let active_summary = self.active_keys_summary();
            if active_summary.is_empty() {
                ui.small("Tip: Right-click any key to hold/lock (e.g. HELP before Reset).");
            } else {
                ui.colored_label(
                    Color32::from_rgb(245, 200, 90),
                    format!("Held: {active_summary}"),
                );
            }
        });
        ui.separator();

        egui::ScrollArea::both()
            .id_salt("soft_kbd_scroll")
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(KEY_GAP);

                // Row 0: PC-98 top function bar (STOP, COPY, f.1..f.10, vf.1..vf.5)
                ui.horizontal(|ui| {
                    self.draw_key_row(
                        ui,
                        &[
                            KeyCap::normal("STOP", 0x60, 1.3),
                            KeyCap::normal("COPY", 0x61, 1.3),
                        ],
                        primary_down,
                        now_ms,
                        events,
                    );
                    ui.add_space(10.0);
                    self.draw_key_row(
                        ui,
                        &[
                            KeyCap::normal("f.1", 0x62, 1.25),
                            KeyCap::normal("f.2", 0x63, 1.25),
                            KeyCap::normal("f.3", 0x64, 1.25),
                            KeyCap::normal("f.4", 0x65, 1.25),
                            KeyCap::normal("f.5", 0x66, 1.25),
                        ],
                        primary_down,
                        now_ms,
                        events,
                    );
                    ui.add_space(8.0);
                    self.draw_key_row(
                        ui,
                        &[
                            KeyCap::normal("f.6", 0x67, 1.25),
                            KeyCap::normal("f.7", 0x68, 1.25),
                            KeyCap::normal("f.8", 0x69, 1.25),
                            KeyCap::normal("f.9", 0x6A, 1.25),
                            KeyCap::normal("f.10", 0x6B, 1.25),
                        ],
                        primary_down,
                        now_ms,
                        events,
                    );
                    ui.add_space(12.0);
                    self.draw_key_row(
                        ui,
                        &[
                            KeyCap::normal("vf.1", 0x52, 1.15),
                            KeyCap::normal("vf.2", 0x53, 1.15),
                            KeyCap::normal("vf.3", 0x54, 1.15),
                            KeyCap::normal("vf.4", 0x55, 1.15),
                            KeyCap::normal("vf.5", 0x56, 1.15),
                        ],
                        primary_down,
                        now_ms,
                        events,
                    );
                });

                ui.add_space(6.0);

                // Lower 3 clusters side-by-side: Main | Edit+Cursor | PC-98 Tenkey
                ui.horizontal_top(|ui| {
                    // Cluster 1: Main typing area (5 rows)
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(KEY_GAP);
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::normal("ESC", 0x00, 1.0),
                                KeyCap::normal("1", 0x01, 1.0),
                                KeyCap::normal("2", 0x02, 1.0),
                                KeyCap::normal("3", 0x03, 1.0),
                                KeyCap::normal("4", 0x04, 1.0),
                                KeyCap::normal("5", 0x05, 1.0),
                                KeyCap::normal("6", 0x06, 1.0),
                                KeyCap::normal("7", 0x07, 1.0),
                                KeyCap::normal("8", 0x08, 1.0),
                                KeyCap::normal("9", 0x09, 1.0),
                                KeyCap::normal("0", 0x0A, 1.0),
                                KeyCap::normal("-", 0x0B, 1.0),
                                KeyCap::normal("^", 0x0C, 1.0),
                                KeyCap::normal("\\", 0x0D, 1.0),
                                KeyCap::normal("BS", 0x0E, 1.25),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::normal("TAB", 0x0F, 1.4),
                                KeyCap::normal("Q", 0x10, 1.0),
                                KeyCap::normal("W", 0x11, 1.0),
                                KeyCap::normal("E", 0x12, 1.0),
                                KeyCap::normal("R", 0x13, 1.0),
                                KeyCap::normal("T", 0x14, 1.0),
                                KeyCap::normal("Y", 0x15, 1.0),
                                KeyCap::normal("U", 0x16, 1.0),
                                KeyCap::normal("I", 0x17, 1.0),
                                KeyCap::normal("O", 0x18, 1.0),
                                KeyCap::normal("P", 0x19, 1.0),
                                KeyCap::normal("@", 0x1A, 1.0),
                                KeyCap::normal("[", 0x1B, 1.0),
                                KeyCap::normal("RETURN", 0x1C, 1.9),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::modifier("CTRL", SCAN_CTRL, 1.3),
                                KeyCap::lock("CAPS", SCAN_CAPS, 1.25),
                                KeyCap::normal("A", 0x1D, 1.0),
                                KeyCap::normal("S", 0x1E, 1.0),
                                KeyCap::normal("D", 0x1F, 1.0),
                                KeyCap::normal("F", 0x20, 1.0),
                                KeyCap::normal("G", 0x21, 1.0),
                                KeyCap::normal("H", 0x22, 1.0),
                                KeyCap::normal("J", 0x23, 1.0),
                                KeyCap::normal("K", 0x24, 1.0),
                                KeyCap::normal("L", 0x25, 1.0),
                                KeyCap::normal(";", 0x26, 1.0),
                                KeyCap::normal(":", 0x27, 1.0),
                                KeyCap::normal("]", 0x28, 1.0),
                                KeyCap::normal("RET", 0x1C, 0.8),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::modifier("SHIFT", SCAN_SHIFT, 2.0),
                                KeyCap::normal("Z", 0x29, 1.0),
                                KeyCap::normal("X", 0x2A, 1.0),
                                KeyCap::normal("C", 0x2B, 1.0),
                                KeyCap::normal("V", 0x2C, 1.0),
                                KeyCap::normal("B", 0x2D, 1.0),
                                KeyCap::normal("N", 0x2E, 1.0),
                                KeyCap::normal("M", 0x2F, 1.0),
                                KeyCap::normal(",", 0x30, 1.0),
                                KeyCap::normal(".", 0x31, 1.0),
                                KeyCap::normal("/", 0x32, 1.0),
                                KeyCap::normal("_", 0x33, 1.0),
                                KeyCap::modifier("SHIFT", SCAN_SHIFT, 2.2),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::lock("カナ", SCAN_KANA, 1.6),
                                KeyCap::modifier("GRPH", SCAN_GRPH, 1.6),
                                KeyCap::normal("NFER", 0x51, 2.0),
                                KeyCap::normal("SPACE", 0x34, 6.2),
                                KeyCap::normal("XFER", 0x35, 2.2),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                    });

                    ui.add_space(10.0);

                    // Cluster 2: Edit & Cursor keys
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(KEY_GAP);
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::normal("ROLL\nUP", 0x36, 1.5),
                                KeyCap::normal("ROLL\nDN", 0x37, 1.5),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::normal("INS", 0x38, 1.5),
                                KeyCap::normal("DEL", 0x39, 1.5),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                        ui.add_space(KEY_HEIGHT + KEY_GAP);
                        ui.horizontal(|ui| {
                            ui.add_space(KEY_UNIT + KEY_GAP);
                            self.draw_key_button(
                                ui,
                                KeyCap::normal("↑", 0x3A, 1.0),
                                primary_down,
                                now_ms,
                                events,
                            );
                        });
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::normal("←", 0x3B, 1.0),
                                KeyCap::normal("↓", 0x3D, 1.0),
                                KeyCap::normal("→", 0x3C, 1.0),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                    });

                    ui.add_space(10.0);

                    // Cluster 3: Authentic PC-9801 4x5 Tenkey block (HOME CLR, HELP, '=', ',' included)
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(KEY_GAP);
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::normal("HOME", 0x3E, 1.25),
                                KeyCap::normal("HELP", 0x3F, 1.25),
                                KeyCap::normal("-", 0x40, 1.0),
                                KeyCap::normal("/", 0x41, 1.0),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::normal("7", 0x42, 1.25),
                                KeyCap::normal("8", 0x43, 1.25),
                                KeyCap::normal("9", 0x44, 1.0),
                                KeyCap::normal("*", 0x45, 1.0),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::normal("4", 0x46, 1.25),
                                KeyCap::normal("5", 0x47, 1.25),
                                KeyCap::normal("6", 0x48, 1.0),
                                KeyCap::normal("+", 0x49, 1.0),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::normal("1", 0x4A, 1.25),
                                KeyCap::normal("2", 0x4B, 1.25),
                                KeyCap::normal("3", 0x4C, 1.0),
                                KeyCap::normal("=", 0x4D, 1.0),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                        self.draw_key_row(
                            ui,
                            &[
                                KeyCap::normal("0", 0x4E, 1.25),
                                KeyCap::normal(",", 0x4F, 1.25),
                                KeyCap::normal(".", 0x50, 1.0),
                                KeyCap::normal("RET", 0x1C, 1.0),
                            ],
                            primary_down,
                            now_ms,
                            events,
                        );
                    });
                });
            });

        // Global release check: if primary button went up anywhere (even after dragging off a key),
        // release the currently pointer-held key (respecting MIN_KEY_HOLD_MS).
        if !primary_down {
            if let Some((code, down_ms)) = self.pointer_held.take() {
                self.finish_normal_key_press(code, down_ms, now_ms, events);
            }
        }
    }

    fn draw_key_row(
        &mut self,
        ui: &mut egui::Ui,
        caps: &[KeyCap],
        primary_down: bool,
        now_ms: u64,
        events: &mut Vec<EmuInputEvent>,
    ) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(KEY_GAP);
            for &cap in caps {
                self.draw_key_button(ui, cap, primary_down, now_ms, events);
            }
        });
    }

    fn draw_key_button(
        &mut self,
        ui: &mut egui::Ui,
        cap: KeyCap,
        primary_down: bool,
        now_ms: u64,
        events: &mut Vec<EmuInputEvent>,
    ) {
        let width = (cap.width_units * KEY_UNIT) + ((cap.width_units - 1.0).max(0.0) * KEY_GAP);
        let (fill, text_color, display_label) = self.key_visual_style(cap);

        let btn = egui::Button::new(RichText::new(display_label).size(11.0).color(text_color))
            .fill(fill)
            .min_size(Vec2::new(width, KEY_HEIGHT))
            .sense(Sense::click_and_drag());
        let resp = ui.add(btn);

        match cap.kind {
            KeyCapKind::Modifier => {
                if resp.clicked() {
                    self.toggle_modifier(cap.scan_code, false, now_ms, events);
                } else if resp.secondary_clicked() {
                    self.toggle_modifier(cap.scan_code, true, now_ms, events);
                }
            }
            KeyCapKind::LockToggle => {
                if resp.clicked() || resp.secondary_clicked() {
                    self.toggle_lock_key(cap.scan_code, now_ms, events);
                }
            }
            KeyCapKind::Normal => {
                if resp.secondary_clicked() || (self.hold_normal_mode && resp.clicked()) {
                    self.toggle_locked_normal_key(cap.scan_code, now_ms, events);
                } else if !self.hold_normal_mode && primary_down && resp.is_pointer_button_down_on()
                {
                    if self.pointer_held.map(|(c, _)| c) != Some(cap.scan_code) {
                        // Release any previously pointer-held key before pressing the new one.
                        if let Some((prev_code, prev_down)) = self.pointer_held.take() {
                            self.finish_normal_key_press(prev_code, prev_down, now_ms, events);
                        }
                        self.press_normal_key(cap.scan_code, now_ms, events);
                    }
                }
            }
        }
    }

    fn key_visual_style(&self, cap: KeyCap) -> (Color32, Color32, String) {
        match cap.kind {
            KeyCapKind::Modifier => match self
                .modifiers
                .get(&cap.scan_code)
                .copied()
                .unwrap_or(ModifierHoldState::Off)
            {
                ModifierHoldState::Off => (
                    Color32::from_rgb(56, 60, 68),
                    Color32::from_rgb(230, 234, 240),
                    cap.label.to_string(),
                ),
                ModifierHoldState::OneShot => (
                    Color32::from_rgb(185, 130, 35),
                    Color32::BLACK,
                    format!("{}*", cap.label),
                ),
                ModifierHoldState::Locked => (
                    Color32::from_rgb(45, 135, 185),
                    Color32::WHITE,
                    format!("{}#", cap.label),
                ),
            },
            KeyCapKind::LockToggle => {
                let active = match cap.scan_code {
                    SCAN_CAPS => self.caps_locked,
                    SCAN_KANA => self.kana_locked,
                    _ => false,
                };
                if active {
                    (
                        Color32::from_rgb(50, 155, 85),
                        Color32::WHITE,
                        format!("{}*", cap.label),
                    )
                } else {
                    (
                        Color32::from_rgb(56, 60, 68),
                        Color32::from_rgb(230, 234, 240),
                        cap.label.to_string(),
                    )
                }
            }
            KeyCapKind::Normal => {
                let is_locked = self.locked_normal_keys.contains(&cap.scan_code);
                let is_pressed = self.pointer_held.map(|(c, _)| c) == Some(cap.scan_code);
                if is_locked {
                    (
                        Color32::from_rgb(190, 80, 60),
                        Color32::WHITE,
                        cap.label.to_string(),
                    )
                } else if is_pressed {
                    (
                        Color32::from_rgb(95, 130, 200),
                        Color32::WHITE,
                        cap.label.to_string(),
                    )
                } else {
                    (
                        Color32::from_rgb(44, 47, 54),
                        Color32::from_rgb(235, 238, 242),
                        cap.label.to_string(),
                    )
                }
            }
        }
    }

    pub fn press_normal_key(&mut self, code: u8, now_ms: u64, events: &mut Vec<EmuInputEvent>) {
        // Cancel any pending deferred release for the same scan code.
        self.pending_releases.retain(|(c, _)| *c != code);
        self.pointer_held = Some((code, now_ms));
        events.push(make_key_event(code, true, now_ms));
    }

    pub fn finish_normal_key_press(
        &mut self,
        code: u8,
        down_ms: u64,
        now_ms: u64,
        events: &mut Vec<EmuInputEvent>,
    ) {
        if self.pointer_held.map(|(c, _)| c) == Some(code) {
            self.pointer_held = None;
        }
        if self.locked_normal_keys.contains(&code) {
            return;
        }
        if now_ms.saturating_sub(down_ms) >= MIN_KEY_HOLD_MS {
            events.push(make_key_event(code, false, now_ms));
            self.release_oneshot_modifiers(now_ms, events);
        } else {
            self.pending_releases
                .push((code, down_ms + MIN_KEY_HOLD_MS));
        }
    }

    pub fn toggle_modifier(
        &mut self,
        code: u8,
        force_lock_toggle: bool,
        now_ms: u64,
        events: &mut Vec<EmuInputEvent>,
    ) {
        let state = self.modifiers.entry(code).or_insert(ModifierHoldState::Off);
        let prev = *state;
        let next = if force_lock_toggle || self.modifier_lock_mode {
            match prev {
                ModifierHoldState::Off => ModifierHoldState::Locked,
                ModifierHoldState::OneShot | ModifierHoldState::Locked => ModifierHoldState::Off,
            }
        } else {
            match prev {
                ModifierHoldState::Off => ModifierHoldState::OneShot,
                ModifierHoldState::OneShot => ModifierHoldState::Locked,
                ModifierHoldState::Locked => ModifierHoldState::Off,
            }
        };
        *state = next;

        let was_down = prev != ModifierHoldState::Off;
        let is_down = next != ModifierHoldState::Off;
        if !was_down && is_down {
            events.push(make_key_event(code, true, now_ms));
        } else if was_down && !is_down {
            events.push(make_key_event(code, false, now_ms));
        }
    }

    pub fn toggle_lock_key(&mut self, code: u8, now_ms: u64, events: &mut Vec<EmuInputEvent>) {
        let slot = match code {
            SCAN_CAPS => &mut self.caps_locked,
            SCAN_KANA => &mut self.kana_locked,
            _ => return,
        };
        *slot = !*slot;
        events.push(make_key_event(code, *slot, now_ms));
    }

    pub fn toggle_locked_normal_key(
        &mut self,
        code: u8,
        now_ms: u64,
        events: &mut Vec<EmuInputEvent>,
    ) {
        if self.locked_normal_keys.remove(&code) {
            events.push(make_key_event(code, false, now_ms));
        } else {
            self.pending_releases.retain(|(c, _)| *c != code);
            self.locked_normal_keys.insert(code);
            events.push(make_key_event(code, true, now_ms));
        }
    }

    fn release_oneshot_modifiers(&mut self, now_ms: u64, events: &mut Vec<EmuInputEvent>) {
        for (&code, state) in &mut self.modifiers {
            if *state == ModifierHoldState::OneShot {
                *state = ModifierHoldState::Off;
                events.push(make_key_event(code, false, now_ms));
            }
        }
    }

    pub fn release_all(&mut self, now_ms: u64, include_locks: bool) -> Vec<EmuInputEvent> {
        let mut events = Vec::new();
        if let Some((code, _)) = self.pointer_held.take() {
            events.push(make_key_event(code, false, now_ms));
        }
        for (code, _) in std::mem::take(&mut self.pending_releases) {
            events.push(make_key_event(code, false, now_ms));
        }
        for code in std::mem::take(&mut self.locked_normal_keys) {
            events.push(make_key_event(code, false, now_ms));
        }
        for (&code, state) in &mut self.modifiers {
            if *state != ModifierHoldState::Off {
                *state = ModifierHoldState::Off;
                events.push(make_key_event(code, false, now_ms));
            }
        }
        if include_locks {
            if self.caps_locked {
                self.caps_locked = false;
                events.push(make_key_event(SCAN_CAPS, false, now_ms));
            }
            if self.kana_locked {
                self.kana_locked = false;
                events.push(make_key_event(SCAN_KANA, false, now_ms));
            }
        }
        events
    }

    fn active_keys_summary(&self) -> String {
        let mut names = Vec::new();
        for (&code, &state) in &self.modifiers {
            match state {
                ModifierHoldState::OneShot => {
                    names.push(format!("{} (1x)", pc98_label_by_scan(code)));
                }
                ModifierHoldState::Locked => {
                    names.push(format!("{} (lock)", pc98_label_by_scan(code)));
                }
                ModifierHoldState::Off => {}
            }
        }
        if self.caps_locked {
            names.push("CAPS".to_string());
        }
        if self.kana_locked {
            names.push("カナ".to_string());
        }
        for &code in &self.locked_normal_keys {
            names.push(pc98_label_by_scan(code).to_string());
        }
        names.join(", ")
    }
}

fn make_key_event(make_code: u8, pressed: bool, timestamp_ms: u64) -> EmuInputEvent {
    let scan_code = if pressed { make_code } else { make_code | 0x80 };
    EmuInputEvent {
        kind: EmuInputKind::Key,
        timestamp_ms,
        fire_cycle: 0,
        scan_code,
        pressed,
        x_rel: 0,
        y_rel: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oneshot_modifier_ctrl_c_auto_releases_after_min_hold() {
        let mut sk = SoftKeyboardState::new();
        let mut ev = Vec::new();

        // Click CTRL (OneShot)
        sk.toggle_modifier(SCAN_CTRL, false, 100, &mut ev);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].scan_code, SCAN_CTRL);
        assert!(ev[0].pressed);
        ev.clear();

        // Quick tap on 'C' (0x2B): pressed at 110ms, released at 120ms (< 60ms)
        sk.press_normal_key(0x2B, 110, &mut ev);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].scan_code, 0x2B);
        ev.clear();

        sk.finish_normal_key_press(0x2B, 110, 120, &mut ev);
        assert!(ev.is_empty(), "break must wait until MIN_KEY_HOLD_MS");

        // Before 170ms: still held
        assert!(sk.poll_pending_releases(150, None).is_empty());

        // At 170ms: releases 'C' (0xAB) AND auto-releases OneShot CTRL (0xF4)
        let released = sk.poll_pending_releases(170, None);
        assert_eq!(released.len(), 2);
        assert_eq!(released[0].scan_code, 0x2B | 0x80);
        assert!(!released[0].pressed);
        assert_eq!(released[1].scan_code, SCAN_CTRL | 0x80);
        assert!(!released[1].pressed);
    }

    #[test]
    fn locked_help_key_reemits_on_reset_and_clears_on_release_all() {
        let mut sk = SoftKeyboardState::new();
        let mut ev = Vec::new();

        sk.toggle_locked_normal_key(0x3F, 100, &mut ev); // Lock HELP
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].scan_code, 0x3F);

        let held = sk.locked_scan_codes_for_reset();
        assert_eq!(held, vec![0x3F]);

        let released = sk.release_all(300, true);
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].scan_code, 0x3F | 0x80);
        assert!(!released[0].pressed);
    }
}
