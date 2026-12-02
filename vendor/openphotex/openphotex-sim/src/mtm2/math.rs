//! Port of `src/sim/mtm2/math.ts`: small vector and rotation helpers for the MTM2 simulation.
//!
//! Axes (§1): world y up; body x right, y up, z forward. Orientation is the Euler triple theta (pitch, about x), phi
//! (roll, about z), psi (yaw, about y), with the body-to-world matrix M = Ry(psi) · Rx(theta) · Rz(phi), stored
//! row-major in 9 numbers. world = M · body, body = Mᵀ · world. The body's forward axis in world is
//! (cosθ sinψ, −sinθ, cosθ cosψ).
//!
//! Also the few JavaScript number rules the TS relies on (NaN-propagating min and max, `Math.round`, `Math.sign`,
//! `ToInt32`), so the port keeps its behaviour on the edge cases.

pub type Vec3 = [f64; 3];
pub type Mat3 = [f64; 9];

pub const TWO_PI: f64 = std::f64::consts::PI * 2.0;

/// Fill `m` with M = Ry(psi) · Rx(theta) · Rz(phi).
pub fn euler_to_matrix(theta: f64, phi: f64, psi: f64, m: &mut Mat3) {
    let (st, ct) = (theta.sin(), theta.cos());
    let (sp, cp) = (phi.sin(), phi.cos());
    let (ss, cs) = (psi.sin(), psi.cos());
    m[0] = ss * sp * st + cs * cp;
    m[1] = st * cp * ss - cs * sp;
    m[2] = ct * ss;
    m[3] = ct * sp;
    m[4] = cp * ct;
    m[5] = -st;
    m[6] = cs * sp * st - cp * ss;
    m[7] = sp * ss + st * cs * cp;
    m[8] = cs * ct;
}

/// The matrix of `euler_to_matrix`, returned.
pub fn euler_matrix(theta: f64, phi: f64, psi: f64) -> Mat3 {
    let mut m = [0.0; 9];
    euler_to_matrix(theta, phi, psi, &mut m);
    m
}

/// M · v (body to world).
pub fn body_to_world(m: &[f64; 9], v: &[f64; 3]) -> Vec3 {
    [
        m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
        m[3] * v[0] + m[4] * v[1] + m[5] * v[2],
        m[6] * v[0] + m[7] * v[1] + m[8] * v[2],
    ]
}

/// Mᵀ · v (world to body).
pub fn world_to_body(m: &[f64; 9], v: &[f64; 3]) -> Vec3 {
    [
        m[0] * v[0] + m[3] * v[1] + m[6] * v[2],
        m[1] * v[0] + m[4] * v[1] + m[7] * v[2],
        m[2] * v[0] + m[5] * v[1] + m[8] * v[2],
    ]
}

/// M · (x, y, z), the TS files' local `toWorld`.
#[inline]
pub(crate) fn to_world(m: &[f64], x: f64, y: f64, z: f64) -> Vec3 {
    [m[0] * x + m[1] * y + m[2] * z, m[3] * x + m[4] * y + m[5] * z, m[6] * x + m[7] * y + m[8] * z]
}

/// Mᵀ · (x, y, z), the TS files' local `toBody`.
#[inline]
pub(crate) fn to_body(m: &[f64], x: f64, y: f64, z: f64) -> Vec3 {
    [m[0] * x + m[3] * y + m[6] * z, m[1] * x + m[4] * y + m[7] * z, m[2] * x + m[5] * y + m[8] * z]
}

#[inline]
pub(crate) fn to_world_v(m: &[f64], v: &[f64; 3]) -> Vec3 {
    to_world(m, v[0], v[1], v[2])
}

#[inline]
pub(crate) fn to_body_v(m: &[f64], v: &[f64; 3]) -> Vec3 {
    to_body(m, v[0], v[1], v[2])
}

/// Euler angles back from a matrix built by euler_to_matrix (theta within ±π/2).
pub fn matrix_to_euler(m: &[f64; 9]) -> Vec3 {
    let theta = max(-1.0, min(1.0, -m[5])).asin();
    [theta, m[3].atan2(m[4]), m[2].atan2(m[8])]
}

/// Wrap to [−π, π].
pub fn wrap_pi(a: f64) -> f64 {
    a - TWO_PI * js_round(a / TWO_PI)
}

/// Wrap to [0, 2π).
pub fn wrap_two_pi(a: f64) -> f64 {
    let a = a % TWO_PI;
    if a < 0.0 { a + TWO_PI } else { a }
}

/// The game's heading of a horizontal direction: atan2(dx, dz), 0 = +z, π/2 = +x.
pub fn heading(dx: f64, dz: f64) -> f64 {
    dx.atan2(dz)
}

pub fn dot(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// a × b.
pub fn cross(a: &[f64; 3], b: &[f64; 3]) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn length(v: &[f64; 3]) -> f64 {
    hypot3(v[0], v[1], v[2])
}

/// Normalise in place; a zero vector becomes (0, 1, 0), as the game's helper does.
pub fn normalize(v: &mut [f64; 3]) {
    let len = length(v);
    if len == 0.0 {
        *v = [0.0, 1.0, 0.0];
        return;
    }
    v[0] /= len;
    v[1] /= len;
    v[2] /= len;
}

#[inline]
pub(crate) fn sub(a: &[f64; 3], b: &[f64; 3]) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
pub(crate) fn add(a: &[f64; 3], b: &[f64; 3]) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
pub(crate) fn scale(a: &[f64; 3], k: f64) -> Vec3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

/// The game's unit vector: (0, 1, 0) for a zero one.
#[inline]
pub(crate) fn unit(a: &[f64; 3]) -> Vec3 {
    let l = length(a);
    if l == 0.0 { [0.0, 1.0, 0.0] } else { [a[0] / l, a[1] / l, a[2] / l] }
}

/// `Math.hypot(x, y, z)`.
#[inline]
pub fn hypot3(x: f64, y: f64, z: f64) -> f64 {
    (x * x + y * y + z * z).sqrt()
}

/// `Math.hypot(x, y)`.
#[inline]
pub fn hypot2(x: f64, y: f64) -> f64 {
    x.hypot(y)
}

/// `Math.max(a, b)`: NaN when either is.
#[inline]
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a > b { a } else { b }
}

/// `Math.min(a, b)`: NaN when either is.
#[inline]
pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a < b { a } else { b }
}

/// `Math.round`: halves go up.
#[inline]
pub fn js_round(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

/// `Math.sign`: 0 for 0, NaN for NaN.
#[inline]
pub fn js_sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        x
    }
}

/// JavaScript's ToInt32, as `x | 0` and the shift operators apply it.
#[inline]
pub fn to_int32(x: f64) -> i32 {
    if !x.is_finite() {
        return 0;
    }
    (x.trunc() as i64) as i32
}
