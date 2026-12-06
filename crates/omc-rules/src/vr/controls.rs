//! A pair of VR controllers as the game's analog joystick and menu navigation, ported from
//! OpenMTM2 `src/game/vr/controls.js` (docs/VR.md, "Controllers"). Pure.

use std::collections::BTreeMap;
use std::f64::consts::PI;

/// Stick dead zone, matching the gamepad's (`STICK_DEAD_ZONE`).
pub const STICK_DEAD_ZONE: f64 = 0.12;
/// Hands as on a wheel: full lock at 70 degrees tilt (`WHEEL_LOCK_RAD`), small dead zone.
pub const WHEEL_LOCK_RAD: f64 = 70.0 * PI / 180.0;
pub const WHEEL_DEAD_ZONE: f64 = 0.04;
/// Closer together than 12 cm, the hands are not on a wheel.
const WHEEL_MIN_SPAN_M: f64 = 0.12;
/// Play about level hands (`WHEEL_REST`).
pub const WHEEL_REST: f64 = 0.03;
/// The game's joystick curve (MONSTER_EXE_ANALYSIS.md section 7).
const JOYSTICK_GAIN: f64 = 1.11;
const JOYSTICK_EXPONENT: f64 = 3.0;
const TRIGGER_THRESHOLD: f64 = 0.02;

/// A controller snapshot in seat space (metres).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct XrHand {
    pub trigger: f64,
    pub trigger_pressed: bool,
    pub squeeze: f64,
    pub squeeze_pressed: bool,
    pub stick: [f64; 2],
    pub stick_pressed: bool,
    /// Lower face button: X on left hand, A on right hand.
    pub face_low: bool,
    /// Upper face button: Y on left hand, B on right hand.
    pub face_high: bool,
    /// Grip position in seat space (metres, x right, y up, -z ahead), for hands-as-a-wheel steering.
    pub position: Option<[f64; 3]>,
    /// Aim ray origin and unit direction in seat space (metres), for menu pointing.
    pub aim_origin: Option<[f64; 3]>,
    pub aim_dir: Option<[f64; 3]>,
}

/// Both controllers for one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct XrHands {
    pub left: Option<XrHand>,
    pub right: Option<XrHand>,
}

/// Steer asked for by hands held as on a wheel (`wheelSteer`): -1 to 1, right positive.
pub fn wheel_steer(left: Option<[f64; 3]>, right: Option<[f64; 3]>) -> Option<f64> {
    let (l, r) = (left?, right?);
    let (dx, dy) = (r[0] - l[0], r[1] - l[1]);
    if dx.hypot(dy) < WHEEL_MIN_SPAN_M {
        return None;
    }
    let tilt = dy.atan2(dx);
    Some((-tilt / WHEEL_LOCK_RAD).clamp(-1.0, 1.0))
}

/// Undoes the game's joystick curve so wheel steering turns road wheels proportionally (`stickForSteer`).
pub fn stick_for_steer(steer: f64, dead_zone: f64) -> f64 {
    if !steer.is_finite() {
        return 0.0;
    }
    let share = steer.abs().min(1.0);
    if share == 0.0 {
        return 0.0;
    }
    steer.signum() * (dead_zone + (1.0 - dead_zone) * share.powf(1.0 / JOYSTICK_EXPONENT) / JOYSTICK_GAIN)
}

fn rested(steer: f64) -> f64 {
    steer.signum() * (steer.abs() - WHEEL_REST).max(0.0) / (1.0 - WHEEL_REST)
}

/// State kept between frames for edge detection and menu stick repeat (`createXrInputMemory`).
#[derive(Debug, Clone, Default)]
pub struct XrInputMemory {
    held: BTreeMap<&'static str, bool>,
    repeat_at: f64,
    direction: Option<MenuDir>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuDir {
    Up,
    Down,
    Left,
    Right,
}

impl XrInputMemory {
    pub fn new() -> Self {
        Self::default()
    }

    fn edge(&mut self, name: &'static str, now: bool) -> bool {
        let before = self.held.get(name).copied().unwrap_or(false);
        self.held.insert(name, now);
        now && !before
    }
}

/// Driving joystick axes produced by VR controllers (`xrDriveInput`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct XrJoystick {
    /// Steering axis (-1 left, +1 right).
    pub x: f64,
    /// Pedal axis (negative forward throttle, positive brake/reverse).
    pub y: f64,
    pub dead_zone: f64,
    pub shift_up: bool,
    pub shift_down: bool,
}

/// Edge-triggered driving actions from VR controllers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct XrDriveActions {
    pub horn: bool,
    pub helicopter: bool,
    pub camera: bool,
    pub pause: bool,
    pub recenter: bool,
    pub yeehaw: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct XrDriveOut {
    pub joystick: Option<XrJoystick>,
    pub actions: XrDriveActions,
}

/// Reads VR controllers as driving input (`xrDriveInput`).
pub fn xr_drive_input(hands: &XrHands, mem: &mut XrInputMemory, wheel_mode: bool) -> XrDriveOut {
    let actions = XrDriveActions {
        horn: mem.edge("horn", hands.right.is_some_and(|h| h.face_low)),
        helicopter: mem.edge("helicopter", hands.right.is_some_and(|h| h.face_high)),
        recenter: mem.edge("recenter", hands.right.is_some_and(|h| h.stick_pressed)),
        camera: mem.edge("camera", hands.left.is_some_and(|h| h.face_low)),
        pause: mem.edge("pause", hands.left.is_some_and(|h| h.face_high)),
        yeehaw: mem.edge("yeehaw", hands.left.is_some_and(|h| h.stick_pressed)),
    };
    let shift_up = mem.edge("shiftUp", hands.right.is_some_and(|h| h.squeeze_pressed));
    let shift_down = mem.edge("shiftDown", hands.left.is_some_and(|h| h.squeeze_pressed));
    if hands.left.is_none() && hands.right.is_none() {
        return XrDriveOut { joystick: None, actions };
    }
    let steer_hand = hands.left.or(hands.right).unwrap();
    let pedal_hand = hands.right.or(hands.left).unwrap();
    let wheel = if wheel_mode {
        wheel_steer(hands.left.and_then(|h| h.position), hands.right.and_then(|h| h.position))
    } else {
        None
    };
    let x = match wheel {
        Some(w) => stick_for_steer(rested(w), WHEEL_DEAD_ZONE),
        None => steer_hand.stick[0],
    };
    let throttle = hands.right.map_or(0.0, |h| h.trigger);
    let brake = hands.left.map_or(0.0, |h| h.trigger);
    let y = if throttle > TRIGGER_THRESHOLD || brake > TRIGGER_THRESHOLD {
        brake - throttle
    } else {
        pedal_hand.stick[1]
    };
    XrDriveOut {
        joystick: Some(XrJoystick { x, y, dead_zone: if wheel.is_some() { WHEEL_DEAD_ZONE } else { STICK_DEAD_ZONE }, shift_up, shift_down }),
        actions,
    }
}

const MENU_PUSH: f64 = 0.6;
const MENU_FIRST_REPEAT_S: f64 = 0.4;
const MENU_REPEAT_S: f64 = 0.15;

/// Menu navigation events from VR controllers (`xrMenuInput`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct XrMenuOut {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub select: bool,
    pub confirm: bool,
    pub back: bool,
}

/// Reads VR controllers as menu keys (`xrMenuInput`, `time` in seconds).
pub fn xr_menu_input(hands: &XrHands, mem: &mut XrInputMemory, time_s: f64) -> XrMenuOut {
    let mut out = XrMenuOut::default();
    let mut dir = None;
    for hand in [hands.left, hands.right].into_iter().flatten() {
        let [sx, sy] = hand.stick;
        if sy.abs() >= MENU_PUSH && sy.abs() >= sx.abs() {
            dir = Some(if sy < 0.0 { MenuDir::Up } else { MenuDir::Down });
        } else if sx.abs() >= MENU_PUSH {
            dir = Some(if sx < 0.0 { MenuDir::Left } else { MenuDir::Right });
        }
        if dir.is_some() {
            break;
        }
    }
    if let Some(d) = dir {
        if mem.direction != Some(d) || time_s >= mem.repeat_at {
            match d {
                MenuDir::Up => out.up = true,
                MenuDir::Down => out.down = true,
                MenuDir::Left => out.left = true,
                MenuDir::Right => out.right = true,
            }
            mem.repeat_at = time_s + if mem.direction != Some(d) { MENU_FIRST_REPEAT_S } else { MENU_REPEAT_S };
        }
    }
    mem.direction = dir;
    let any = |f: fn(&XrHand) -> bool| [hands.left, hands.right].into_iter().flatten().any(|h| f(&h));
    out.select = mem.edge("menuSelect", any(|h| h.trigger_pressed));
    out.confirm = mem.edge("menuConfirm", any(|h| h.face_low));
    out.back = mem.edge("menuBack", any(|h| h.face_high));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_steering_and_triggers() {
        assert_eq!(wheel_steer(Some([0.0, 0.0, -0.3]), Some([0.05, 0.0, -0.3])), None, "too close");
        let level = wheel_steer(Some([-0.15, 0.0, -0.3]), Some([0.15, 0.0, -0.3])).unwrap();
        assert!(level.abs() < 1e-9);
        // Right hand lower turns right (+).
        let right = wheel_steer(Some([-0.15, 0.1, -0.3]), Some([0.15, -0.1, -0.3])).unwrap();
        assert!(right > 0.4);
        let mut mem = XrInputMemory::new();
        let hands = XrHands {
            left: Some(XrHand { stick: [-0.5, 0.0], trigger: 0.2, face_low: true, ..Default::default() }),
            right: Some(XrHand { trigger: 0.9, face_low: true, squeeze_pressed: true, ..Default::default() }),
        };
        let out = xr_drive_input(&hands, &mut mem, false);
        let j = out.joystick.unwrap();
        assert_eq!(j.x, -0.5);
        assert!((j.y - (0.2 - 0.9)).abs() < 1e-9);
        assert!(j.shift_up && out.actions.horn && out.actions.camera);
        // Held buttons do not re-trigger on next frame.
        let out2 = xr_drive_input(&hands, &mut mem, false);
        assert!(!out2.actions.horn && !out2.actions.camera && !out2.joystick.unwrap().shift_up);
    }

    #[test]
    fn menu_stick_repeats_after_delay() {
        let mut mem = XrInputMemory::new();
        let down = XrHands { right: Some(XrHand { stick: [0.0, 0.8], ..Default::default() }), left: None };
        assert!(xr_menu_input(&down, &mut mem, 1.0).down);
        assert!(!xr_menu_input(&down, &mut mem, 1.2).down);
        assert!(xr_menu_input(&down, &mut mem, 1.45).down);
        assert!(!xr_menu_input(&down, &mut mem, 1.5).down);
        assert!(xr_menu_input(&down, &mut mem, 1.61).down);
    }
}
