// SPDX-License-Identifier: GPL-2.0-or-later
//
// Derived from XTulator (`XTulator/modules/video/sdlconsole.c`) and adapted for Rust / SDL3.
// Original work: Copyright (C) 2020 Mike Chambers (GPL-2.0-or-later).

use qutebee_core::sync_state::FrameBuffer;
use sdl3::mouse::MouseButton;
use sdl3::render::{Canvas, ScaleMode, Texture, TextureAccess};
use sdl3::video::Window;
use sdl3::{EventPump, Sdl};

use core::cmp::{max, min};
use sdl3::event::Event;
use sdl3::keyboard::{Keycode, Scancode};
use sdl3::pixels::PixelFormat;

use qutebee_core::machine::now_us_from_epoch;
use qutebee_core::sync_state::{EmuInputEvent, EmuInputKind};
use qutebee_core::types::{MAX_FB_HEIGHT, MAX_FB_WIDTH, WIN_HEIGHT, WIN_WIDTH};

#[cfg(debug_assertions)]
const CURSOR_IMAGE_BYTES: &[u8] = include_bytes!("../../assets/mouse_cursor.png");

pub struct SdlConsole {
    #[cfg(debug_assertions)]
    cursor_tex: Texture<'static>,
    event_pump: EventPump,
    last_scale_mode: Option<ScaleMode>,
    texture: Texture<'static>,
    canvas: Canvas<Window>,
    context: Sdl,
    frame_time: [u64; 30],
    frame_idx: u8,
    title: String,
    lasttime: u64,
    grabbed: bool,
    ctrl_pressed: bool,
    alt_pressed: bool,
    last_fb_width: u32,
    last_fb_height: u32,
    mouse_sensitivity: f32,
    #[cfg(debug_assertions)]
    cursor_x: f32,
    #[cfg(debug_assertions)]
    cursor_y: f32,
    #[cfg(debug_assertions)]
    cursor_w: u32,
    #[cfg(debug_assertions)]
    cursor_h: u32,
}

impl SdlConsole {
    pub fn new(title: String, context: Sdl, mouse_sensitivity: f32) -> SdlConsole {
        let video = context.video().unwrap();
        let event_pump = context.event_pump().unwrap();
        let window = video
            .window(title.as_str(), WIN_WIDTH, WIN_HEIGHT)
            .position_centered()
            .build()
            .unwrap();
        let canvas = window.into_canvas();
        let tc = canvas.texture_creator();
        let tex = tc
            .create_texture(
                PixelFormat::ARGB8888,
                TextureAccess::Streaming,
                MAX_FB_WIDTH,
                MAX_FB_HEIGHT,
            )
            .unwrap();
        let texture = unsafe { std::mem::transmute::<Texture<'_>, Texture<'static>>(tex) };

        #[cfg(debug_assertions)]
        let (cursor_tex, cw, ch) = {
            let img = image::load_from_memory(CURSOR_IMAGE_BYTES)
                .expect("failed to decode the cursor image");
            let img = img.to_rgba8();
            let (cw, ch) = img.dimensions();
            let raw = img.into_raw();
            let mut cursor_surface =
                sdl3::surface::Surface::new(cw, ch, sdl3::pixels::PixelFormat::ARGB8888)
                    .expect("failed to create cursor surface");
            cursor_surface.with_lock_mut(|pixels: &mut [u8]| {
                for (dst, src) in pixels.chunks_exact_mut(4).zip(raw.chunks_exact(4)) {
                    let argb = ((src[3] as u32) << 24)
                        | ((src[0] as u32) << 16)
                        | ((src[1] as u32) << 8)
                        | (src[2] as u32);
                    dst.copy_from_slice(&argb.to_ne_bytes());
                }
            });
            let cursor_tex = tc
                .create_texture_from_surface(&cursor_surface)
                .expect("failed to create cursor texture");
            let cursor_tex =
                unsafe { std::mem::transmute::<Texture<'_>, Texture<'static>>(cursor_tex) };
            (cursor_tex, cw, ch)
        };

        Self {
            #[cfg(debug_assertions)]
            cursor_tex,
            texture,
            canvas,
            event_pump,
            context,
            last_scale_mode: None,
            frame_time: [0; 30],
            frame_idx: 0,
            title,
            lasttime: 0,
            grabbed: false,
            ctrl_pressed: false,
            alt_pressed: false,
            last_fb_width: WIN_WIDTH,
            last_fb_height: WIN_HEIGHT,
            mouse_sensitivity,
            #[cfg(debug_assertions)]
            cursor_x: 0.0,
            #[cfg(debug_assertions)]
            cursor_y: 0.0,
            #[cfg(debug_assertions)]
            cursor_w: cw,
            #[cfg(debug_assertions)]
            cursor_h: ch,
        }
    }

    pub fn blit(&mut self, fb: FrameBuffer) {
        let curtime = now_us_from_epoch();
        let v8 = bytemuck::cast_slice(&fb.pixels);
        let update_rect = sdl3::rect::Rect::new(0, 0, fb.width, fb.height);
        if self
            .texture
            .update(Some(update_rect), v8, fb.stride)
            .is_err()
        {
            panic!("texture.update() failed");
        }
        self.last_fb_width = fb.width;
        self.last_fb_height = fb.height;
        let dst_rect = self.canvas.viewport();
        let dst_w = dst_rect.width();
        let dst_h = dst_rect.height();
        let exact_or_integer = fb.width > 0
            && fb.height > 0
            && dst_w >= fb.width
            && dst_h >= fb.height
            && (dst_w % fb.width == 0)
            && (dst_h % fb.height == 0);
        let scale_mode = if exact_or_integer {
            ScaleMode::Nearest
        } else {
            ScaleMode::Linear
        };
        if self.last_scale_mode != Some(scale_mode) {
            self.texture.set_scale_mode(scale_mode);
            self.last_scale_mode = Some(scale_mode);
        }
        self.canvas.clear();
        let src_rect = sdl3::rect::Rect::new(0, 0, fb.width, fb.height);
        if self.canvas.copy(&self.texture, src_rect, dst_rect).is_err() {
            panic!("canvas.copy() failed")
        }
        // --- software cursor (debug-only: guest OS/app renders its own cursor in release) ---
        #[cfg(debug_assertions)]
        if self.grabbed {
            let cursor_dst = sdl3::rect::Rect::new(
                self.cursor_x as i32,
                self.cursor_y as i32,
                self.cursor_w,
                self.cursor_h,
            );
            let _ = self.canvas.copy(&self.cursor_tex, None, cursor_dst);
        }
        self.canvas.present();

        let lasttime = self.lasttime;

        if lasttime != 0 {
            let s = {
                let idx = min(self.frame_idx as usize, self.frame_time.len() - 1);
                self.frame_time[idx] = curtime.saturating_sub(lasttime);
                self.frame_idx += 1;
                if self.frame_idx >= 30 {
                    self.frame_idx = 0;
                    let mut avgcount: u64 = 0;
                    let mut curavg = 0;
                    for item in &self.frame_time {
                        if *item != 0 {
                            curavg += item;
                            avgcount += 1;
                        }
                    }
                    let avg_us = curavg as f64 / max(1, avgcount) as f64;
                    let fps = 1_000_000.0 / avg_us.max(1.0);
                    format!("{:.2} FPS", fps)
                } else {
                    String::from("")
                }
            };
            if !s.is_empty() {
                self.set_title(&s);
            }
        }
        self.lasttime = curtime;
    }

    pub fn poll_events(&mut self) -> Vec<EmuInputEvent> {
        let mut events: Vec<EmuInputEvent> = Vec::new();
        let mut pending_grab: Option<bool> = None;

        for event in self.event_pump.poll_iter() {
            let ts_ms = |ts: u64| -> u64 { ts / 1_000_000 };
            let grabbed_now = pending_grab.unwrap_or(self.grabbed);
            match event {
                Event::Quit { .. } => {
                    events.push(EmuInputEvent {
                        kind: EmuInputKind::Quit,
                        timestamp_ms: 0,
                        fire_cycle: 0,
                        scan_code: 0,
                        pressed: false,
                        x_rel: 0,
                        y_rel: 0,
                    });
                }
                Event::KeyDown {
                    keycode: Some(keycode),
                    scancode: Some(scancode),
                    repeat,
                    timestamp,
                    ..
                } => {
                    match keycode {
                        Keycode::LCtrl | Keycode::RCtrl => self.ctrl_pressed = true,
                        Keycode::LAlt | Keycode::RAlt => self.alt_pressed = true,
                        _ => {}
                    }
                    match keycode {
                        Keycode::F11 => {
                            if repeat {
                                continue;
                            }
                            events.push(EmuInputEvent {
                                kind: EmuInputKind::Debug1,
                                timestamp_ms: ts_ms(timestamp),
                                fire_cycle: 0,
                                scan_code: 0,
                                pressed: true,
                                x_rel: 0,
                                y_rel: 0,
                            });
                        }
                        Keycode::F12 => {
                            if repeat {
                                continue;
                            }
                            events.push(EmuInputEvent {
                                kind: EmuInputKind::Debug2,
                                timestamp_ms: ts_ms(timestamp),
                                fire_cycle: 0,
                                scan_code: 0,
                                pressed: true,
                                x_rel: 0,
                                y_rel: 0,
                            });
                        }
                        _ => {
                            if repeat {
                                continue;
                            }
                            let emu_scan_code = Self::translate_scancode(scancode);
                            if emu_scan_code != 0x00 {
                                events.push(EmuInputEvent {
                                    kind: EmuInputKind::Key,
                                    timestamp_ms: ts_ms(timestamp),
                                    fire_cycle: 0,
                                    scan_code: emu_scan_code,
                                    pressed: true,
                                    x_rel: 0,
                                    y_rel: 0,
                                });
                            }
                        }
                    }
                }
                Event::KeyUp {
                    keycode: Some(keycode),
                    scancode,
                    timestamp,
                    ..
                } => {
                    match keycode {
                        Keycode::LCtrl | Keycode::RCtrl => self.ctrl_pressed = false,
                        Keycode::LAlt | Keycode::RAlt => self.alt_pressed = false,
                        _ => {}
                    }
                    match keycode {
                        Keycode::F11 => {
                            events.push(EmuInputEvent {
                                kind: EmuInputKind::Debug1,
                                timestamp_ms: ts_ms(timestamp),
                                fire_cycle: 0,
                                scan_code: 0,
                                pressed: false,
                                x_rel: 0,
                                y_rel: 0,
                            });
                        }
                        Keycode::F12 => {
                            events.push(EmuInputEvent {
                                kind: EmuInputKind::Debug2,
                                timestamp_ms: ts_ms(timestamp),
                                fire_cycle: 0,
                                scan_code: 0,
                                pressed: false,
                                x_rel: 0,
                                y_rel: 0,
                            });
                        }
                        _ => {
                            let sdl_sc = scancode;
                            let emu_scan_code = if let Some(sc) = sdl_sc {
                                Self::translate_scancode(sc) | 0x80
                            } else {
                                0x80
                            };
                            if emu_scan_code != 0x80 {
                                events.push(EmuInputEvent {
                                    kind: EmuInputKind::Key,
                                    timestamp_ms: ts_ms(timestamp),
                                    fire_cycle: 0,
                                    scan_code: emu_scan_code,
                                    pressed: false,
                                    x_rel: 0,
                                    y_rel: 0,
                                });
                            }
                        }
                    }
                }
                Event::MouseMotion {
                    xrel,
                    yrel,
                    timestamp,
                    ..
                } => {
                    if grabbed_now {
                        let (win_w, win_h) = self.canvas.window().size();
                        let scale_x = self.last_fb_width as f32 / win_w.max(1) as f32;
                        let scale_y = self.last_fb_height as f32 / win_h.max(1) as f32;
                        let scaled_xrel = xrel * scale_x * self.mouse_sensitivity;
                        let scaled_yrel = yrel * scale_y * self.mouse_sensitivity;
                        #[cfg(debug_assertions)]
                        {
                            self.cursor_x += xrel * self.mouse_sensitivity;
                            self.cursor_y += yrel * self.mouse_sensitivity;
                        }
                        events.push(EmuInputEvent {
                            kind: EmuInputKind::MouseMove,
                            timestamp_ms: ts_ms(timestamp),
                            fire_cycle: 0,
                            scan_code: 0,
                            pressed: false,
                            x_rel: (-128.0f32).max(scaled_xrel.min(127.0f32)) as i32,
                            y_rel: (-128.0f32).max(scaled_yrel.min(127.0f32)) as i32,
                        });
                    }
                }
                Event::MouseButtonDown {
                    mouse_btn,
                    timestamp,
                    ..
                } => {
                    let mut handled = false;
                    match mouse_btn {
                        MouseButton::Left => {
                            if !grabbed_now {
                                pending_grab = Some(true);
                                handled = true;
                            } else if self.ctrl_pressed && self.alt_pressed {
                                pending_grab = Some(false);
                                handled = true;
                            }
                        }
                        MouseButton::Middle if grabbed_now => {
                            pending_grab = Some(false);
                            handled = true;
                        }
                        _ => {}
                    }
                    if handled {
                        continue;
                    }
                    if grabbed_now {
                        let kind = match mouse_btn {
                            MouseButton::Left => EmuInputKind::MouseLeft,
                            MouseButton::Right => EmuInputKind::MouseRight,
                            _ => EmuInputKind::None,
                        };
                        if kind != EmuInputKind::None {
                            events.push(EmuInputEvent {
                                kind,
                                timestamp_ms: ts_ms(timestamp),
                                fire_cycle: 0,
                                scan_code: 0,
                                pressed: true,
                                x_rel: 0,
                                y_rel: 0,
                            });
                        }
                    }
                }
                Event::MouseButtonUp {
                    mouse_btn,
                    timestamp,
                    ..
                } if grabbed_now => {
                    let kind = match mouse_btn {
                        MouseButton::Left => EmuInputKind::MouseLeft,
                        MouseButton::Right => EmuInputKind::MouseRight,
                        _ => EmuInputKind::None,
                    };
                    if kind != EmuInputKind::None {
                        events.push(EmuInputEvent {
                            kind,
                            timestamp_ms: ts_ms(timestamp),
                            fire_cycle: 0,
                            scan_code: 0,
                            pressed: false,
                            x_rel: 0,
                            y_rel: 0,
                        });
                    }
                }
                _ => {}
            }
        }
        if let Some(enable) = pending_grab {
            self.mousegrab(enable);
        }
        events
    }

    pub fn sdl_ticks(&self) -> u64 {
        sdl3::timer::ticks()
    }

    pub fn set_title(&mut self, title: &str) {
        let title = { format!("{} - {}", self.title, title) };
        if self.canvas.window_mut().set_title(&title).is_err() {
            panic!("window.set_title() failed");
        }
    }

    fn mousegrab(&mut self, enable: bool) {
        let context = self.context.clone();
        let mouse = context.mouse();
        let window = self.canvas.window();
        mouse.set_relative_mouse_mode(window, enable);
        mouse.show_cursor(!enable);
        #[cfg(debug_assertions)]
        if enable {
            let (ww, wh) = window.size();
            self.cursor_x = ((ww as f32) - (self.cursor_w as f32)) / 2.0;
            self.cursor_y = ((wh as f32) - (self.cursor_h as f32)) / 2.0;
        }
        self.grabbed = enable;
    }

    fn translate_scancode(code: Scancode) -> u8 {
        match code {
            Scancode::Escape => 0x01,
            Scancode::_1 => 0x02,
            Scancode::_2 => 0x03,
            Scancode::_3 => 0x04,
            Scancode::_4 => 0x05,
            Scancode::_5 => 0x06,
            Scancode::_6 => 0x07,
            Scancode::_7 => 0x08,
            Scancode::_8 => 0x09,
            Scancode::_9 => 0x0A,
            Scancode::_0 => 0x0B,
            Scancode::Minus => 0x0C,
            Scancode::Equals => 0x0D,
            Scancode::Backspace => 0x0E,
            Scancode::Tab => 0x0F,
            Scancode::Q => 0x10,
            Scancode::W => 0x11,
            Scancode::E => 0x12,
            Scancode::R => 0x13,
            Scancode::T => 0x14,
            Scancode::Y => 0x15,
            Scancode::U => 0x16,
            Scancode::I => 0x17,
            Scancode::O => 0x18,
            Scancode::P => 0x19,
            Scancode::LeftBracket => 0x1A,
            Scancode::RightBracket => 0x1B,
            Scancode::Return => 0x1C,
            Scancode::Return2 => 0x1C,
            Scancode::KpEnter => 0x1C,
            Scancode::LCtrl => 0x1D,
            Scancode::A => 0x1E,
            Scancode::S => 0x1F,
            Scancode::D => 0x20,
            Scancode::F => 0x21,
            Scancode::G => 0x22,
            Scancode::H => 0x23,
            Scancode::J => 0x24,
            Scancode::K => 0x25,
            Scancode::L => 0x26,
            Scancode::Semicolon => 0x27,
            Scancode::Apostrophe => 0x28,
            Scancode::Grave => 0x29,
            Scancode::LShift => 0x2A,
            Scancode::Backslash => 0x2B,
            Scancode::Z => 0x2C,
            Scancode::X => 0x2D,
            Scancode::C => 0x2E,
            Scancode::V => 0x2F,
            Scancode::B => 0x30,
            Scancode::N => 0x31,
            Scancode::M => 0x32,
            Scancode::Comma => 0x33,
            Scancode::Period => 0x34,
            Scancode::Slash => 0x35,
            Scancode::RShift => 0x36,
            Scancode::KpMultiply => 0x37,
            Scancode::LAlt => 0x38,
            Scancode::Space => 0x39,
            Scancode::CapsLock => 0x3A,
            Scancode::F1 => 0x3B,
            Scancode::F2 => 0x3C,
            Scancode::F3 => 0x3D,
            Scancode::F4 => 0x3E,
            Scancode::F5 => 0x3F,
            Scancode::F6 => 0x40,
            Scancode::F7 => 0x41,
            Scancode::F8 => 0x42,
            Scancode::F9 => 0x43,
            Scancode::F10 => 0x44,
            Scancode::NumLockClear => 0x45,
            Scancode::ScrollLock => 0x46,
            Scancode::Kp7 => 0x47,
            Scancode::Home => 0x47,
            Scancode::Kp8 => 0x48,
            Scancode::Up => 0x48,
            Scancode::Kp9 => 0x49,
            Scancode::PageUp => 0x49,
            Scancode::KpMinus => 0x4A,
            Scancode::Kp4 => 0x4B,
            Scancode::Left => 0x4B,
            Scancode::Kp5 => 0x4C,
            Scancode::Kp6 => 0x4D,
            Scancode::Right => 0x4D,
            Scancode::KpPlus => 0x4E,
            Scancode::Kp1 => 0x4F,
            Scancode::End => 0x4F,
            Scancode::Kp2 => 0x50,
            Scancode::Down => 0x50,
            Scancode::Kp3 => 0x51,
            Scancode::PageDown => 0x51,
            Scancode::Kp0 => 0x52,
            Scancode::Insert => 0x52,
            Scancode::KpPeriod => 0x53,
            Scancode::Delete => 0x53,
            _ => 0x00,
        }
    }
}
