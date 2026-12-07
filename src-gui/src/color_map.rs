// SPDX-License-Identifier: GPL-2.0-or-later

use eframe::egui::Color32;

// --- Shared status / notice colors ---
/// Error messages, missing entries, failures.
pub const STATUS_ERROR: Color32 = Color32::from_rgb(235, 95, 85);
/// Success messages, found entries.
pub const STATUS_OK: Color32 = Color32::from_rgb(110, 200, 120);
/// "Restart required to apply" warnings.
pub const RESTART_REQUIRED_WARNING: Color32 = Color32::from_rgb(230, 185, 90);
/// Duplicate host key binding warnings.
pub const DUPLICATE_KEYMAP_WARNING: Color32 = Color32::from_rgb(235, 180, 75);
/// Hints for options that are inactive with the current settings.
pub const INACTIVE_HINT_GRAY: Color32 = Color32::from_rgb(175, 175, 175);
/// Labels of keymap entries customized by the user.
pub const CUSTOM_BINDING_BLUE: Color32 = Color32::from_rgb(130, 200, 255);
/// "Press any host key" capture prompt.
pub const CAPTURE_PROMPT_AMBER: Color32 = Color32::from_rgb(245, 200, 80);
/// Summary of currently held keys on the soft keyboard.
pub const HELD_KEYS_AMBER: Color32 = Color32::from_rgb(245, 200, 90);

// --- Soft keyboard key cap colors ---
/// Background of keys in their default (off / not pressed) state.
pub const KEY_CAP_DEFAULT_BG: Color32 = Color32::from_rgb(56, 60, 68);
/// Text color of keys in their default (off / not pressed) state.
pub const KEY_CAP_DEFAULT_FG: Color32 = Color32::from_rgb(230, 234, 240);
/// Background of modifier keys in one-shot state.
pub const KEY_CAP_ONESHOT_BG: Color32 = Color32::from_rgb(185, 130, 35);
/// Background of modifier keys in locked state.
pub const KEY_CAP_LOCKED_BG: Color32 = Color32::from_rgb(45, 135, 185);
/// Background of lock toggle keys while active (CAPS/KANA on).
pub const KEY_CAP_ACTIVE_BG: Color32 = Color32::from_rgb(50, 155, 85);
/// Background of normal keys held by hold-lock.
pub const KEY_CAP_HOLD_LOCKED_BG: Color32 = Color32::from_rgb(190, 80, 60);
/// Background of normal keys while pressed with the pointer.
pub const KEY_CAP_PRESSED_BG: Color32 = Color32::from_rgb(95, 130, 200);
/// Background of normal keys in idle state.
pub const KEY_CAP_IDLE_BG: Color32 = Color32::from_rgb(44, 47, 54);
/// Text color of normal keys in idle state.
pub const KEY_CAP_IDLE_FG: Color32 = Color32::from_rgb(235, 238, 242);

// --- Disk activity LED colors ---
pub const LED_WRITE_FILL: Color32 = Color32::from_rgb(235, 75, 65);
pub const LED_WRITE_STROKE: Color32 = Color32::from_rgb(255, 160, 150);
pub const LED_READ_FILL: Color32 = Color32::from_rgb(65, 225, 95);
pub const LED_READ_STROKE: Color32 = Color32::from_rgb(165, 255, 180);
pub const LED_IDLE_PRESENT_FILL: Color32 = Color32::from_rgb(45, 72, 50);
pub const LED_IDLE_PRESENT_STROKE: Color32 = Color32::from_rgb(85, 120, 90);
pub const LED_IDLE_ABSENT_FILL: Color32 = Color32::from_rgb(200, 200, 200);
pub const LED_IDLE_ABSENT_STROKE: Color32 = Color32::from_rgb(88, 92, 102);
