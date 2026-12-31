//! A host's own driveline (`src/sim/mtm2/truck/driveline-hook.ts`). NOT the game's: an opt-in host choice
//! (`StepContext::driveline`, OpenMTM2's extensions). Where one is given it takes the place of the game's gearbox, engine,
//! brakes and tire forces for that truck; the rest of the step stays the game's. Without one `step_truck` is the game's, to
//! the bit. `step_evo_truck` takes one in the same way. What else changes with one is in the TypeScript file's head.

/// One wheel, 0 to 3: front right, front left, rear right, rear left. The last three are the driveline's to set.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DrivelineWheel {
    pub on_ground: bool,
    /// The most force the tire can hold, lb; 0 in the air.
    pub grip: f64,
    /// The contact's speed along the wheel's heading and across it, ft/s; 0 in the air.
    pub road_speed: f64,
    pub side_speed: f64,
    /// The wheel's heading against the truck's.
    pub steer_cos: f64,
    pub steer_sin: f64,
    /// The hub in the truck's own axes, ft: to its side and forward.
    pub hub_x: f64,
    pub hub_z: f64,
    /// rad/s: after the last step as given, after this one as set.
    pub spin: f64,
    /// The forces on the truck along the wheel's heading and across it, lb. 0 as given.
    pub force: f64,
    pub side_force: f64,
}

/// The truck for one step. The last five are the driveline's to set.
#[derive(Debug, Clone, PartialEq)]
pub struct TruckDriveline {
    pub dt: f64,
    /// Total and forward speed, ft/s.
    pub speed: f64,
    pub forward_speed: f64,
    pub throttle: f64,
    pub brake_front: f64,
    pub brake_rear: f64,
    pub auto_shift: bool,
    /// The driver's shift, +1, -1 or 0, and whether one counts with the automatic gearbox too.
    pub shift_request: i32,
    pub auto_override: bool,
    pub mass_slug: f64,
    pub weight_lb: f64,
    /// Slug ft2, about the upright axis.
    pub yaw_inertia: f64,
    pub tire_radius_ft: f64,
    pub wheels: [DrivelineWheel; 4],
    /// The gear in the game's numbers (`gear`); forward gears past the third count on.
    pub gear: i32,
    pub rpm: f64,
    /// 4x4 Evolution's transfer case: 0 two-wheel drive, 1 4WD High, 2 4WD Low. 0 under MTM's model, which has none.
    pub transfer: i32,
    /// The driveline's own moment on the body about its side axis, lb ft; negative lifts the nose. 0 as given.
    pub pitch_moment: f64,
    /// Whether the truck is being driven, so that it is not put to rest while it hardly moves. False as given.
    pub driving: bool,
}

pub trait DrivelineHook {
    fn drive(&self, truck: &mut TruckDriveline);
}
