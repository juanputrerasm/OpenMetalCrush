//! What the race takes from the settings, as OpenMTM2's race screen reads `context.settings`
//! (`src/ui/screens/race.js`): the session's driving options in its init payload (`autoShift`, `steeringResponse`,
//! the CP3 steering model, `cp4SubstepsOffline`, `cp4Collision`, `shiftInAuto`, `checkpointHeli`, `autoStage`, Full
//! Autopilot), the keyboard and gamepad bindings, the pad's pedals, dead zone, steering and rumble, the camera
//! options (`cameraSystem`, `zModeCameras`, `shortViewCycle`, `cameraClearance`, `chaseFov`, `cameraTiltSwap`,
//! `inertiaLens`, the free look, the saved `view`) and the draw distance (`drawCells`). A command line option still
//! overrides its setting for a dev run.

use omc_rules::camera_look::LookOptions;
use omc_rules::camera_rig::RigSettings;
use omc_rules::input::gamepad::{pad_dead_zone, PadPedals};
use omc_rules::input::pad_bindings::{merge_pad_bindings, PadBindings};
use omc_rules::settings::{Cp4Collision, PadSteeringSetting, Settings, SteerModel};
use omc_sim::SessionInit;

/// A terrain cell, feet (`TERRAIN_CELL_FT`).
pub const TERRAIN_CELL_FT: f32 = 32.0;

/// The draw distance, feet: `drawCells` held to 16..256 cells (race.js `drawDistance`).
pub fn draw_distance_ft(s: &Settings) -> f32 {
    s.draw_cells.clamp(16, 256) as f32 * TERRAIN_CELL_FT
}

/// The camera options (race.js `viewList`, `shortViews`, `placeCamera`'s options, `lookOptions`).
pub fn rig_settings(s: &Settings, camera_system: Option<&str>) -> RigSettings {
    RigSettings {
        camera_system: camera_system.unwrap_or(s.camera_system_id()).to_string(),
        z_mode_cameras: s.z_mode_cameras,
        short_view_cycle: s.short_view_cycle.then(|| s.short_views.clone()),
        camera_clearance: s.camera_clearance,
        follow_slope: s.camera_follow_slope,
        advanced_follow_hill: s.advanced_follow_hill,
        balanced_follow_hill: s.balanced_follow_hill,
        momentary_cockpit_look_back: s.momentary_cockpit_look_back,
        momentary_external_look_back: s.momentary_external_look_back,
        chase_fov: Some(s.chase_fov),
        tilt_swap: s.camera_tilt_swap,
        inertia_lens: s.inertia_lens,
        look: LookOptions { enabled: s.free_look, invert: s.free_look_invert, hold: s.free_look_hold, drag: s.free_look_drag },
    }
}

/// A value kept for each view (`settings.cameraTilt`, `settings.cameraZoom`: `{ [view]: number }`) as the rig takes it:
/// keys that are view numbers, values that are finite numbers.
pub fn kept_by_view(stored: &serde_json::Map<String, serde_json::Value>) -> std::collections::BTreeMap<u32, f64> {
    stored
        .iter()
        .filter_map(|(k, v)| Some((k.parse::<u32>().ok().filter(|_| k.bytes().all(|b| b.is_ascii_digit()))?, v.as_f64().filter(|x| x.is_finite())?)))
        .collect()
}

/// The rig's kept values as stored (`{ [view]: number }`); a whole number stays one, as race.js's rounded tilt.
pub fn stored_by_view(kept: &std::collections::BTreeMap<u32, f64>) -> serde_json::Map<String, serde_json::Value> {
    kept.iter()
        .map(|(k, v)| {
            let value = if v.fract() == 0.0 && v.abs() < 1e15 { serde_json::Value::from(*v as i64) } else { serde_json::Value::from(*v) };
            (k.to_string(), value)
        })
        .collect()
}

/// The gamepad as the race reads it each frame (`createGamepadInput` with the settings' getters, `createRumble`).
#[derive(Debug, Clone)]
pub struct PadSettings {
    pub pedals: PadPedals,
    pub bindings: PadBindings,
    pub dead_zone: f64,
    pub steering: omc_rules::input::drive::PadSteering,
    pub rumble: bool,
    /// 0..1 (`padRumbleStrength` / 100).
    pub rumble_strength: f64,
    pub rumble_level: u8,
}

impl PadSettings {
    pub fn of(s: &Settings) -> PadSettings {
        PadSettings {
            pedals: PadPedals::parse(s.pad_pedals.as_str()),
            bindings: merge_pad_bindings(Some(&s.pad_bindings)),
            dead_zone: pad_dead_zone(Some(s.pad_dead_zone as f64)),
            steering: match s.pad_steering {
                PadSteeringSetting::Digital => omc_rules::input::drive::PadSteering::Digital,
                PadSteeringSetting::Analog => omc_rules::input::drive::PadSteering::Analog,
            },
            rumble: s.pad_rumble,
            rumble_strength: s.pad_rumble_strength as f64 / 100.0,
            rumble_level: s.pad_rumble_level,
        }
    }
}

/// The session's driving options from the settings (race.js's init payload, around its line 893). `demo`: every
/// truck drives itself; `player`: the player's grid slot.
pub fn apply_to_init(init: &mut SessionInit, s: &Settings, demo: bool, player: Option<usize>) {
    init.auto_shift = Some(s.auto_shift);
    init.shift_in_auto = s.shift_in_auto;
    init.checkpoint_heli = s.checkpoint_heli;
    init.heli_response = s.heli_response;
    init.cp4_rules_055 = omc_sim::init::Cp4Rules055 {
        drag_no_heli: s.cp4_drag_no_heli,
        drag_stay_crashed: s.cp4_drag_stay_crashed,
        drag_sideways_dq: s.cp4_drag_sideways_dq,
        heli_segment_start: s.cp4_heli_segment_start,
        cpu_self_right: s.cp4_cpu_self_right,
        low_speed_neutral: s.cp4_low_speed_neutral,
        flip_hold: s.cp4_flip_hold,
    };
    init.steering_response = Some(s.steering_response as f64);
    init.steer_curve_mode = Some(if s.steer_model == SteerModel::Expo { 1 } else { 0 });
    init.steer_range = Some(s.steer_range as f64);
    init.steer_expo = Some(s.steer_expo as f64);
    init.steer_speed_sens = Some(s.steer_speed_sens as f64);
    init.cp4_substeps_offline = s.cp4_substeps_offline;
    init.cp4_hit_spin = s.cp4_hit_spin;
    init.cp4_collision = Some(if s.cp4_collision == Cp4Collision::Classic { "classic" } else { "triangles" }.to_string());
    // A CP4 track's models and any other track's surface models collide by their triangles under the OpenMTM2 physics
    // unless CP4 collisions is Classic boxes (race.js `cp4TrackTriangles`, `surfaceTriangles`).
    if s.cp4_collision == Cp4Collision::Classic {
        init.cp4_track_triangles = false;
        init.surface_triangles = false;
    }
    if let Some(r) = init.race.as_mut() {
        r.auto_stage = s.auto_stage;
    }
    // Full Autopilot (Options, Advanced): the player's truck drives itself too, as in a demo.
    if let Some(p) = player.and_then(|p| init.trucks.get_mut(p)) {
        if s.full_autopilot || demo {
            p.autopilot = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `settings.cameraTilt` and `cameraZoom` as race.js stores them, `{ "14": -1200, "19": 1.21 }`.
    #[test]
    fn views_kept_values_round_trip() {
        let stored: serde_json::Map<String, serde_json::Value> = serde_json::from_str(r#"{ "14": -1200, "19": 1.21, "x": 2, "3": "a" }"#).unwrap();
        let kept = kept_by_view(&stored);
        assert_eq!(kept.into_iter().collect::<Vec<_>>(), vec![(14, -1200.0), (19, 1.21)]);
        let back = stored_by_view(&kept_by_view(&stored));
        assert_eq!(serde_json::Value::Object(back).to_string(), r#"{"14":-1200,"19":1.21}"#);
    }

    #[test]
    fn the_draw_distance_and_the_cameras_follow_the_settings() {
        let mut s = Settings::default();
        assert_eq!(draw_distance_ft(&s), 128.0 * 32.0);
        s.draw_cells = 999;
        assert_eq!(draw_distance_ft(&s), 256.0 * 32.0);
        s.short_view_cycle = true;
        s.camera_tilt_swap = true;
        s.momentary_external_look_back = false;
        s.set_hill_following(omc_rules::settings::HillFollowing::Balanced);
        let r = rig_settings(&s, Some("mtm2"));
        assert_eq!(r.camera_system, "mtm2");
        assert_eq!(r.short_view_cycle, Some(vec![0, 1, 2]));
        assert!(r.tilt_swap);
        assert!(r.advanced_follow_hill && r.balanced_follow_hill && !r.follow_slope);
        assert!(r.momentary_cockpit_look_back && !r.momentary_external_look_back);
        let p = PadSettings::of(&s);
        assert!((p.rumble_strength - 0.7).abs() < 1e-9);
    }
}
