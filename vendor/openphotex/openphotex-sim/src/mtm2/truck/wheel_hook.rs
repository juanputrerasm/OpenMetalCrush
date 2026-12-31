//! A host's say in a wheel's drive (`src/sim/mtm2/truck/wheel-hook.ts`). NOT the game's: an opt-in host choice
//! (`StepContext::wheel_hook`, OpenMTM2's extensions). Without one `step_truck` is the game's, to the bit; with one, the
//! values as given are the game's own. No handling rule lives here: the host brings its own.

/// A host's say in one wheel's drive, before it is worked out. As given, every value is the game's own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelDrive {
    pub wheel: usize,
    pub on_ground: bool,
    pub dt: f64,
    /// Total and forward speed of the truck, and the wheel's speed over the ground along its heading, ft/s.
    pub speed: f64,
    pub forward_speed: f64,
    pub road_speed: f64,
    pub gear_ratio: f64,
    pub throttle: f64,
    pub rpm: f64,
    /// The wheel's spin after the last step, rad/s.
    pub previous_spin: f64,
    /// May be changed: the service brake on this wheel, 0 to 1; the rpm the torque is read at; a factor on the torque.
    pub brake: f64,
    pub torque_rpm: f64,
    pub torque_scale: f64,
}

/// The same wheel once its forces are known (on the ground only).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelForce {
    /// The engine's and the brake's force before the tire's limit, and that limit, lb.
    pub drive: f64,
    pub drag: f64,
    pub limit: f64,
    /// May be changed: the force on the ground along the wheel, lb; the wheel's spin, rad/s; a factor on the grip left
    /// for cornering.
    pub force: f64,
    pub spin: f64,
    pub grip_scale: f64,
}

/// Optional handling a host adds to the wheels.
pub trait WheelHook {
    /// Every wheel, in the air too (its brake slows the engine there).
    fn before_drive(&self, w: &mut WheelDrive);
    /// A wheel on the ground, always after `before_drive` of the same wheel.
    fn after_drive(&self, w: &WheelDrive, f: &mut WheelForce);
}
