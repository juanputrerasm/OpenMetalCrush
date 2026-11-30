//! GOLD mode in the race, ported from OpenMTM2 `src/ui/gold-mode.js` (MONSTER_EXE_ANALYSIS.md section 15) over the
//! typed codes of `src/game/cheats.js` (omc-rules `cheats`) and the zoom of `src/game/z-zoom.js` (omc-rules
//! `z_zoom`). Typing GOLD during a race turns the game's debug keys on and off; FRAME shows the frame rate. With GOLD:
//!
//!   R        reverse the course
//!   Ctrl+T   the player's autopilot: off, auto throttle, full autopilot
//!   Ctrl+Y   slew mode: the race stands still and the truck the camera is on is moved by hand (arrows move, Q and A
//!            up and down, End and Page Down yaw, Home and Page Up roll, F5 and F8 pitch, Shift faster)
//!   Z        Z mode: the technical overlay; - and + zoom the view (0.5x to 16x), Ctrl+L loads a SIT by name, X stops
//!            the computer trucks' autopilot and starts it again
//!   0        a screenshot (4 in slew mode)
//!   Ctrl+W   the weather cycle, through the weathers the track allows
//!
//! Alt works in place of Ctrl, as in OpenMTM2. The Z-mode cameras option gives the zoom and Ctrl+L in any race.
//!
//!   Ctrl+B   the collision boxes: wireframe, solid, off (`render/collision-overlay.js`)
//!
//! Not yet here, as they need the renderer's or the mixer's help: DANCE's oscilloscope of the mixer and TREX's dinosaur (`REX.BIN` in place of the player's truck). The codes are
//! recognised and say so.

use omc_rules::cheats::{cheat_typed, type_key};
use omc_rules::z_zoom::{held_zoom, kept_zoom, zoom_factor, ZOOM_HOLD_S, ZOOM_MAX, ZOOM_MIN, ZOOM_ONE, ZOOM_STEP};
use omc_sim::session::{Command, CommandResult, Slew};
use std::collections::HashSet;

const AUTOPILOT_NAMES: [&str; 3] = ["off", "auto throttle", "full autopilot"];

fn on_off(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

/// What a key asks of the race besides a session command.
#[derive(Debug, Clone, PartialEq)]
pub enum GoldAct {
    /// Ctrl+W: this weather now (`setWeather`).
    Weather(i32),
    /// Ctrl+L: ask for a track by its SIT's name.
    LoadSit,
    /// 0 (4 in slew mode): save the next picture.
    Screenshot,
    /// Ctrl+B: the collision boxes' next mode (render/collision-overlay.js).
    CollisionBoxes,
    /// The zoom changed: kept for the next races with the option (`onZoom`).
    KeepZoom(f64),
}

/// A key's outcome: whether GOLD took it, what to say, what to do.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GoldKey {
    pub taken: bool,
    pub flash: Option<String>,
    pub acts: Vec<GoldAct>,
}

/// GOLD's state for one race (`createGoldMode`).
#[derive(Debug)]
pub struct Gold {
    pub gold: bool,
    pub fps: bool,
    pub slew: bool,
    pub autopilot: u8,
    pub z_mode: bool,
    pub zoom_value: f64,
    /// The Z-mode cameras option.
    z_cameras: bool,
    typed: String,
    down: HashSet<String>,
    hold_way: f64,
    held_for: f64,
    /// The pad's D-pad zoom held (`padZoom`): -1 out, +1 in, 0 none; and for how long.
    pad_way: f64,
    pad_for: f64,
    frame_s: f64,
    pub shots: u32,
}

fn is_zoom_out(code: &str) -> bool {
    code == "Minus" || code == "NumpadSubtract"
}

fn is_zoom_in(code: &str) -> bool {
    code == "Equal" || code == "NumpadAdd"
}

impl Gold {
    /// `saved_zoom`: the option's zoom kept from the last race (`settings.zModeZoom`).
    pub fn new(z_cameras: bool, saved_zoom: f64) -> Gold {
        let zoom_value = if z_cameras { kept_zoom(saved_zoom).unwrap_or(ZOOM_ONE) } else { ZOOM_ONE };
        Gold { gold: false, fps: false, slew: false, autopilot: 0, z_mode: false, zoom_value, z_cameras, typed: String::new(), down: HashSet::new(), hold_way: 0.0, held_for: 0.0, pad_way: 0.0, pad_for: 0.0, frame_s: 1.0 / 60.0, shots: 0 }
    }

    /// The view's zoom factor (`camera.zoom`).
    pub fn zoom(&self) -> f64 {
        zoom_factor(self.zoom_value)
    }

    /// The pad's zoom this frame (`padZoom`): the D-pad's zoom buttons while the race is driven, else 0.
    pub fn pad_zoom(&mut self, way: f64) {
        self.pad_way = if way > 0.0 { 1.0 } else if way < 0.0 { -1.0 } else { 0.0 };
    }

    fn z_keys(&self) -> bool {
        self.z_mode || self.z_cameras
    }

    fn zoom_text(&self) -> String {
        format!("Zoom {}x", (self.zoom() * 100.0).round() / 100.0)
    }

    fn set_zoom(&mut self, value: f64, out: &mut GoldKey) {
        self.zoom_value = value.clamp(ZOOM_MIN, ZOOM_MAX);
        if self.z_cameras {
            out.acts.push(GoldAct::KeepZoom(self.zoom_value));
        }
    }

    /// Whether GOLD takes this key for its screenshot, so a number key picks no view (`claims`).
    pub fn claims(&self, code: &str, chord: bool) -> bool {
        self.gold && !chord && (code == "Digit0" || (self.slew && code == "Digit4"))
    }

    /// GOLD switched off hands the truck back: its autopilot off, slew mode over (`handBack`).
    fn hand_back(&mut self, ask: &mut dyn FnMut(Command) -> Option<CommandResult>) {
        if self.autopilot != 0 {
            self.autopilot = 0;
            ask(Command::Autopilot(Some(0)));
        }
        if self.slew {
            self.slew = false;
            ask(Command::Slew(Some(false)));
        }
    }

    /// A key went down (`onKeyDown`). `chord`: Ctrl or Alt held. `ask` runs a session command and answers.
    pub fn key_down(
        &mut self, code: &str, repeat: bool, chord: bool, shift: bool, weather: (i32, Option<u32>), ask: &mut dyn FnMut(Command) -> Option<CommandResult>,
    ) -> GoldKey {
        let (weather, weather_mask) = weather;
        let mut out = GoldKey::default();
        self.down.insert(code.to_string());
        if repeat {
            out.taken = self.hold_way != 0.0 && (is_zoom_out(code) || is_zoom_in(code));
            return out;
        }
        if !chord {
            self.typed = type_key(&self.typed, code);
            match cheat_typed(&self.typed) {
                Some("GOLD") => {
                    self.gold = !self.gold;
                    self.typed.clear();
                    out.flash = Some(format!("GOLD {}", on_off(self.gold)));
                    if !self.gold {
                        self.hand_back(ask);
                    }
                }
                Some("FRAME") => {
                    self.fps = !self.fps;
                    self.typed.clear();
                }
                Some(c @ ("DANCE" | "TREX")) => {
                    self.typed.clear();
                    out.flash = Some(format!("{c} is not available in this version yet."));
                }
                _ => {}
            }
        }
        if self.z_keys() {
            let zoom_key = !chord && (self.z_mode || shift);
            if zoom_key && is_zoom_out(code) {
                self.set_zoom(self.zoom_value + ZOOM_STEP, &mut out);
                self.hold_way = -1.0;
                self.held_for = 0.0;
                out.flash = Some(self.zoom_text());
                out.taken = true;
                return out;
            }
            if zoom_key && is_zoom_in(code) {
                self.set_zoom(self.zoom_value - ZOOM_STEP, &mut out);
                self.hold_way = 1.0;
                self.held_for = 0.0;
                out.flash = Some(self.zoom_text());
                out.taken = true;
                return out;
            }
            if chord && code == "KeyL" {
                out.acts.push(GoldAct::LoadSit);
                out.taken = true;
                return out;
            }
        }
        if self.z_mode && !chord && code == "KeyX" {
            if let Some(CommandResult::Bool(on)) = ask(Command::CpuStop) {
                out.flash = Some(format!("Computer trucks: {}", if on { "stopped" } else { "driving" }));
            }
            out.taken = true;
            return out;
        }
        if !self.gold {
            return out;
        }
        if code == "KeyR" && !chord {
            if let Some(CommandResult::Bool(on)) = ask(Command::Reverse) {
                out.flash = Some(format!("Reverse course: {}", on_off(on)));
            }
            return out;
        }
        if chord && code == "KeyT" {
            if let Some(CommandResult::Level(n)) = ask(Command::Autopilot(None)) {
                self.autopilot = n;
                out.flash = Some(format!("Autopilot: {}", AUTOPILOT_NAMES[(n as usize).min(2)]));
            }
            out.taken = true;
            return out;
        }
        if chord && code == "KeyB" {
            out.acts.push(GoldAct::CollisionBoxes);
            out.taken = true;
            return out;
        }
        if chord && code == "KeyW" {
            let next = omc_rules::weather::next_weather(weather, weather_mask);
            out.acts.push(GoldAct::Weather(next));
            out.flash = Some(format!("Weather: {}.", omc_rules::weather::weather_name(next)));
            out.taken = true;
            return out;
        }
        if chord && code == "KeyY" {
            if let Some(CommandResult::Bool(on)) = ask(Command::Slew(None)) {
                self.slew = on;
                out.flash = Some(format!("Slew mode: {}", on_off(on)));
            }
            out.taken = true;
            return out;
        }
        if code == "Digit0" || (self.slew && code == "Digit4") {
            out.acts.push(GoldAct::Screenshot);
            out.taken = true;
            return out;
        }
        if code == "KeyZ" && !chord {
            self.z_mode = !self.z_mode;
            if !self.z_mode && !self.z_cameras {
                self.zoom_value = ZOOM_ONE;
            }
            out.flash = Some(format!("Z mode: {}", on_off(self.z_mode)));
            out.taken = true;
        }
        out
    }

    pub fn key_up(&mut self, code: &str) {
        self.down.remove(code);
        if (self.hold_way < 0.0 && is_zoom_out(code)) || (self.hold_way > 0.0 && is_zoom_in(code)) || code.starts_with("Shift") {
            self.hold_way = 0.0;
        }
    }

    /// The slew input for the session: held keys as -1, 0 or 1 per axis (`slewInput`), on the truck the camera is on.
    pub fn slew_input(&self, truck: usize) -> Option<Slew> {
        if !self.slew {
            return None;
        }
        let d = |c: &str| self.down.contains(c);
        let axis = |plus: &str, minus: &str| (d(plus) as i32 - d(minus) as i32) as f64;
        Some(Slew {
            truck: Some(truck),
            fast: d("ShiftLeft") || d("ShiftRight"),
            forward: axis("ArrowUp", "ArrowDown"),
            right: axis("ArrowRight", "ArrowLeft"),
            up: axis("KeyQ", "KeyA"),
            yaw: axis("PageDown", "End"),
            roll: axis("PageUp", "Home"),
            pitch: axis("F8", "F5"),
        })
    }

    /// Per frame (`afterRender` and `stepHold`): the held zoom, and the overlay's lines (FRAME's rate, Z mode's panel).
    pub fn frame(&mut self, dt: f64, level: &str, triangles: u64, models: usize, flash: &mut Option<String>, keep: &mut Option<f64>) -> Vec<String> {
        if dt > 0.0 {
            let shift = self.down.contains("ShiftLeft") || self.down.contains("ShiftRight");
            if self.hold_way != 0.0 && !(self.z_keys() && (self.z_mode || shift)) {
                self.hold_way = 0.0;
            }
            let mut way = 0.0;
            if self.hold_way != 0.0 {
                self.held_for += dt;
                if self.held_for > ZOOM_HOLD_S {
                    way = self.hold_way;
                }
            }
            if self.pad_way != 0.0 && self.z_keys() {
                // The D-pad's first touch is one of the game's steps, as a key's; held, it goes on as a key does.
                if self.pad_for == 0.0 {
                    self.zoom_value = (self.zoom_value - self.pad_way * ZOOM_STEP).clamp(ZOOM_MIN, ZOOM_MAX);
                    if self.z_cameras {
                        *keep = Some(self.zoom_value);
                    }
                }
                self.pad_for += dt;
                if self.pad_for > ZOOM_HOLD_S {
                    way = self.pad_way;
                }
            } else {
                self.pad_for = 0.0;
            }
            if way != 0.0 {
                self.zoom_value = held_zoom(self.zoom_value, way, dt).clamp(ZOOM_MIN, ZOOM_MAX);
                *flash = Some(self.zoom_text());
                if self.z_cameras {
                    *keep = Some(self.zoom_value);
                }
            }
            self.frame_s += (dt - self.frame_s) * 0.1;
        }
        let mut lines = Vec::new();
        if self.fps {
            lines.push(format!("fps : {:.1}", 1.0 / self.frame_s));
        }
        if self.z_mode {
            lines.push(self.zoom_text());
            lines.push(format!("Level {level}"));
            lines.push(format!("Polygons {triangles}"));
            lines.push(format!("Models {models}"));
        }
        lines
    }

    /// The next screenshot's file name (`vel0001.png`; saved here as a BMP, the renderer's picture format).
    pub fn next_shot(&mut self) -> String {
        self.shots += 1;
        format!("vel{:04}.bmp", self.shots)
    }
}

/// Ctrl+L's question (`showPrompt`): "Load a track by its .SIT name:", answered with Enter (Some(name)) or left with
/// Cancel (Some(None)); None while it is up.
pub fn show_prompt(ctx: &egui::Context, strings: &omc_rules::strings::Strings, text: &mut String) -> Option<Option<String>> {
    let mut out = None;
    egui::Window::new(strings.tr("Load track")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
        ui.label(strings.tr("Load a track by its .SIT name:"));
        let r = ui.text_edit_singleline(text);
        r.request_focus();
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            out = Some(Some(text.clone()));
        }
        ui.horizontal(|ui| {
            if ui.button(strings.tr("OK")).clicked() {
                out = Some(Some(text.clone()));
            }
            if ui.button(strings.tr("Cancel")).clicked() {
                out = Some(None);
            }
        });
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(g: &mut Gold, word: &str, ask: &mut dyn FnMut(Command) -> Option<CommandResult>) -> GoldKey {
        let mut last = GoldKey::default();
        for c in word.chars() {
            last = g.key_down(&format!("Key{c}"), false, false, false, (0, None), ask);
            g.key_up(&format!("Key{c}"));
        }
        last
    }

    #[test]
    fn gold_turns_the_keys_on_and_off_and_hands_the_truck_back() {
        let mut sent = Vec::new();
        let mut ask = |c: Command| {
            let r = match &c {
                Command::Autopilot(None) => Some(CommandResult::Level(2)),
                Command::Slew(None) => Some(CommandResult::Bool(true)),
                _ => Some(CommandResult::None),
            };
            sent.push(format!("{c:?}"));
            r
        };
        let mut g = Gold::new(false, ZOOM_ONE);
        assert_eq!(g.key_down("KeyT", false, true, false, (0, None), &mut ask), GoldKey::default(), "nothing without GOLD");
        assert_eq!(typed(&mut g, "GOLD", &mut ask).flash.as_deref(), Some("GOLD on"));
        assert_eq!(g.key_down("KeyT", false, true, false, (0, None), &mut ask).flash.as_deref(), Some("Autopilot: full autopilot"));
        g.key_down("KeyY", false, true, false, (0, None), &mut ask);
        assert!(g.slew);
        assert!(g.claims("Digit4", false));
        assert_eq!(g.slew_input(3).map(|s| s.truck), Some(Some(3)));
        typed(&mut g, "GOLD", &mut ask);
        assert!(!g.slew && g.autopilot == 0);
        assert!(sent.iter().any(|s| s == "Autopilot(Some(0))") && sent.iter().any(|s| s == "Slew(Some(false))"));
    }

    #[test]
    fn z_mode_zooms_in_the_games_steps() {
        let mut ask = |_: Command| None;
        let mut g = Gold::new(false, ZOOM_ONE);
        typed(&mut g, "GOLD", &mut ask);
        g.key_down("KeyZ", false, false, false, (0, None), &mut ask);
        assert!(g.z_mode);
        let k = g.key_down("Equal", false, false, false, (0, None), &mut ask);
        assert!(k.taken);
        assert_eq!(g.zoom_value, ZOOM_ONE - ZOOM_STEP);
        g.key_down("KeyZ", false, false, false, (0, None), &mut ask);
        assert_eq!(g.zoom_value, ZOOM_ONE, "leaving Z mode puts the view's zoom back");
        let w = g.key_down("KeyW", false, true, false, (0, None), &mut ask);
        assert_eq!(w.acts, vec![GoldAct::Weather(omc_rules::weather::next_weather(0, None))]);
    }
}
