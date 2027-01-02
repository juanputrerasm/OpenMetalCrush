//! The rendering adapters for the extension modes, ported from OpenMTM2 `src/render/extensions/loader.js`. Core race
//! and replay code uses only this API: `ExtensionScene::new` from the race's plain `dress` data (a `marker` colour asks
//! for the arrow over one truck: Tag's It, the robber, the chase's suspect), `update_marker` and `update` each frame of
//! a race (a replay calls neither but the dressing stays), and `needs` for the pipelines to build while the track loads
//! (`gpu`). The modes' parts: `party_scene` (Hockey's and Soccer's dressing), `it_marker` (the arrow), `combat_scene`
//! (Combat's, Deathmatch's and Loose Wheels' wheels, debris and smoke). Time Attack's ghost truck is race.js's
//! (`ghostTruck`), drawn by the renderer from `RaceDraw::ghost` with `gpu`'s pipeline.

pub mod combat_scene;
pub mod gpu;
pub mod it_marker;
pub mod party_scene;

use combat_scene::{CombatDraw, CombatInput, CombatScene};
use gpu::{ExtensionFrame, Needs};
use serde_json::Value;

/// An sRGB colour as the shaders take it (linear, three.js's `Color.set` into the working space), with its opacity.
pub fn srgb(c: [u8; 3], alpha: f32) -> [f32; 4] {
    let lin = |v: u8| {
        let x = v as f32 / 255.0;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    [lin(c[0]), lin(c[1]), lin(c[2]), alpha]
}

/// `#rrggbb` as a colour.
pub fn hex_colour(hex: &str) -> Option<[u8; 3]> {
    let h = hex.strip_prefix('#')?;
    let v = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6)?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// A race's extension scene (`createExtensionScene`).
pub struct ExtensionScene {
    dressing: party_scene::Dressing,
    marker: Option<[u8; 3]>,
    running: Option<CombatScene>,
    wheels: Option<CombatScene>,
    ghost: bool,
    /// The arrow's triangles this frame (`updateMarker`).
    marker_now: Vec<gpu::MarkerVertex>,
}

impl ExtensionScene {
    /// From the race's `dress` (none: the track's race), whether Loose Wheels rides on it (`looseWheels`), and whether
    /// the race draws a see-through ghost truck (Time Attack's best lap or a Hall of Fame recording).
    pub fn new(dress: Option<&Value>, loose_wheels: bool, ghost: bool) -> ExtensionScene {
        let mode = dress.and_then(|d| d.get("mode")).and_then(Value::as_str).unwrap_or("");
        let colour = dress.and_then(|d| d.get("marker")).and_then(Value::as_str).or((mode == "tag").then_some(omc_rules::extensions::tag::IT_COLOUR));
        // The boards are the track's own models (`party_scene::board_models`, added before it loads); the glass is drawn here.
        let mut dressing = party_scene::dress_extension(dress);
        dressing.lit.clear();
        ExtensionScene {
            dressing,
            marker: colour.and_then(hex_colour),
            running: omc_rules::extensions::uses_combat_damage(mode).then(CombatScene::new),
            // Loose Wheels (a mutator beside any mode) draws its wheels, stubs and parts as Combat does.
            wheels: loose_wheels.then(CombatScene::new),
            ghost,
            marker_now: Vec::new(),
        }
    }

    /// The pipelines the scene draws with, built while the track loads.
    pub fn needs(&self) -> Needs {
        Needs {
            boards: !self.dressing.lit.is_empty(),
            glass: !self.dressing.glass.is_empty(),
            combat: self.running.is_some() || self.wheels.is_some(),
            marker: self.marker.is_some(),
            ghost: self.ghost,
        }
    }

    /// The goals' tints (`tintObjects`): each placed object's SIT index and its team's colour.
    pub fn tints(&self) -> &[(i64, [u8; 3])] {
        &self.dressing.tints
    }

    /// The arrow over the truck at `pos` (game feet), or hidden (`updateMarker`), facing `camera`; `time` in seconds.
    pub fn update_marker(&mut self, pos: Option<[f64; 3]>, camera: &it_marker::MarkerCamera, time: f64) {
        self.marker_now = match self.marker {
            Some(c) => it_marker::marker_vertices(pos, camera, time, c),
            None => Vec::new(),
        };
    }

    /// What a mode draws as it runs, each frame of a race (`update`): Combat's from its state, Loose Wheels' from its
    /// (`wheels`, in Combat's shape). Returns the frame for the GPU and what the renderer and the effects do with the
    /// trucks (their looks, the loose tires, the sparks).
    pub fn update(&mut self, input: &CombatInput, wheels: Option<&Value>) -> (ExtensionFrame, CombatDraw) {
        let mut draw = CombatDraw::default();
        if let Some(c) = self.running.as_mut() {
            draw = c.update(input);
        }
        if let Some(w) = self.wheels.as_mut() {
            let more = w.update(&CombatInput { state: wheels, ..*input });
            merge(&mut draw, more);
        }
        (self.frame_with(&mut draw), draw)
    }

    /// The frame without a running mode (a replay: the dressing and nothing that runs).
    pub fn still_frame(&self) -> ExtensionFrame {
        ExtensionFrame { lit: self.dressing.lit.clone(), glass: self.dressing.glass.clone(), ..Default::default() }
    }

    fn frame_with(&self, draw: &mut CombatDraw) -> ExtensionFrame {
        let mut lit = self.dressing.lit.clone();
        lit.append(&mut draw.lit);
        ExtensionFrame { lit, glass: self.dressing.glass.clone(), sprites: std::mem::take(&mut draw.sprites), glows: std::mem::take(&mut draw.glows), marker: self.marker_now.clone() }
    }
}

fn merge(a: &mut CombatDraw, b: CombatDraw) {
    a.lit.extend(b.lit);
    a.sprites.extend(b.sprites);
    a.glows.extend(b.glows);
    a.loose.extend(b.loose);
    a.sparks.extend(b.sparks);
    // A wheel taken off by either is off; the larger wobble shows.
    for (i, l) in b.looks.into_iter().enumerate() {
        match a.looks.get_mut(i) {
            Some(x) => {
                for w in 0..4 {
                    x.hidden_tires[w] |= l.hidden_tires[w];
                    x.wobble[w] = x.wobble[w].max(l.wobble[w]);
                }
                for k in 0..2 {
                    x.hidden_axles[k] |= l.hidden_axles[k];
                }
            }
            None => a.looks.push(l),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_what_the_mode_draws_is_built() {
        assert!(!ExtensionScene::new(None, false, false).needs().any());
        assert_eq!(ExtensionScene::new(Some(&json!({ "mode": "tag" })), false, false).needs(), Needs { marker: true, ..Default::default() });
        assert_eq!(ExtensionScene::new(Some(&json!({ "mode": "race-rumble", "marker": "#ff3b30" })), false, false).needs(), Needs { marker: true, ..Default::default() });
        assert_eq!(ExtensionScene::new(Some(&json!({ "mode": "combat" })), false, false).needs(), Needs { combat: true, ..Default::default() });
        assert_eq!(ExtensionScene::new(Some(&json!({ "mode": "race-rumble" })), true, false).needs(), Needs { combat: true, ..Default::default() });
        assert_eq!(ExtensionScene::new(None, false, true).needs(), Needs { ghost: true, ..Default::default() });
        assert_eq!(srgb([255, 255, 255], 1.0), [1.0, 1.0, 1.0, 1.0]);
    }
}
