//! Port of `src/sim/evo/driveline.ts`: the 4x4 Evolution driveline (OpenMTM2 docs/EVO2_PHYSICS.md §5.3, §6): torque
//! curve, drivetrain inertia, gearbox, wheelspin, centre split and axle differentials. Gear numbers are MTM2's.

use crate::evo::spec::EvoVehicleSpec;
use crate::mtm2::constants::gear;
use crate::mtm2::math::max;
use crate::mtm2::truck::controls::ControlState;
use crate::mtm2::truck::drivetrain::hold_after_shift;
use std::f64::consts::PI;

const TWO_PI: f64 = PI * 2.0;
const MPH_PER_FT_S: f64 = 0.681818;

/// `list[i]` for a JS index: None past either end.
fn at(list: &[f64], i: i32) -> Option<f64> {
    usize::try_from(i).ok().and_then(|i| list.get(i)).copied()
}

/// Ratio of a gear number (0 in Park and Neutral and past the table).
pub fn evo_gear_ratio(spec: &EvoVehicleSpec, gear: i32) -> f64 {
    at(&spec.gear_ratios, gear - 1).unwrap_or(0.0)
}

/// Torque at an rpm at full throttle: the table every 500 rpm, linear between entries (0x559cb0, at most 23 entries).
/// Past the table's last entry the game reads on into the next fields; the port holds the last entry (stock tables
/// reach past the redline, so this only matters for a short table).
pub fn evo_torque_at(table: &[f64], rpm: f64) -> f64 {
    let Some(&last) = table.last() else { return 0.0 };
    if table.len() == 1 || rpm >= (table.len() - 1) as f64 * 500.0 {
        return last;
    }
    let i = (rpm / 500.0).floor().clamp(0.0, 22.0);
    // A NaN rpm indexes nothing: NaN, as the TS's `table[NaN]` arithmetic gives.
    if i.is_nan() {
        return f64::NAN;
    }
    let k = i as usize;
    (rpm - i * 500.0) / 500.0 * (table[k + 1] - table[k]) + table[k]
}

/// The drivetrain's inertia in a gear (0x55a6b0).
pub fn evo_drive_inertia(spec: &EvoVehicleSpec, gear: i32, final_ratio: f64) -> f64 {
    let ratio = (evo_gear_ratio(spec, gear) * 0.8).abs() * final_ratio;
    (at(&spec.gear_inertia, gear - 1).unwrap_or(0.0) + 0.8) * ratio * ratio + final_ratio * 1.2 * final_ratio + 11.0
}

/// The gearbox step (0x553fb0) on the controls (the TS `EvoGearbox` is a subset of them). Automatic: up one gear from
/// first upwards when the rpm reaches the upshift rpm and the speed is past the upshift speed of the gear; down one
/// from second upwards when the rpm falls under the downshift rpm and the speed under the downshift speed. Manual: one
/// gear per request, down to Park. Park holds both brakes.
pub fn step_evo_gearbox(
    b: &mut ControlState, spec: &EvoVehicleSpec, rpm: f64, forward_speed: f64, final_ratio: f64, tire_radius: f64,
    mut auto_shift: bool,
) {
    let circumference = tire_radius * TWO_PI;
    let shift_speed = |g: i32, at_rpm: f64| {
        let ratio = evo_gear_ratio(spec, g) * 60.0 * final_ratio;
        if ratio != 0.0 { ((circumference * at_rpm) / ratio) * MPH_PER_FT_S } else { f64::INFINITY }
    };
    let mph = forward_speed * MPH_PER_FT_S;
    // A request in automatic (`auto_override`, the port's): taken as the manual box would, then held to the redline.
    let taken = auto_shift && b.auto_override && b.shift_request != 0;
    if taken {
        auto_shift = false;
    }
    let gear_before = b.gear;
    // Held: up only at the limiter, which keeps the rpm at redline - 250 at most (step.rs).
    let up_rpm = if b.shift_hold { max(spec.upshift_rpm, spec.redline - 250.0) } else { spec.upshift_rpm };
    let up = if auto_shift {
        rpm >= up_rpm && b.gear >= gear::FIRST && (b.gear as f64) < spec.max_gear && shift_speed(b.gear, up_rpm) < mph
    } else {
        b.shift_request > 0 && (b.gear as f64) < spec.max_gear
    };
    if up {
        b.gear += 1;
    }
    let down = if auto_shift {
        rpm < spec.dnshift_rpm && b.gear > gear::FIRST && mph < shift_speed(b.gear, spec.dnshift_rpm)
    } else {
        b.shift_request < 0 && b.gear > gear::PARK
    };
    if down {
        b.gear -= 1;
    }
    hold_after_shift(b, taken, auto_shift, gear_before);
    b.shift_request = 0;
    if b.gear == gear::PARK {
        b.brake_front = 1.0;
        b.brake_rear = 1.0;
    }
}

/// Wheelspin (0x559af0): a tire's slip value against its drive force. `grip_coef` is the tire's CF * mu * weather *
/// tread and `fmax` its friction capacity (0 in the air).
pub fn evo_step_slip(
    mut slip: f64, drive: f64, speed: f64, grip_coef: f64, fmax: f64, on_ground: bool, inertia: f64, dt: f64,
) -> f64 {
    let mut threshold = 200.0 * 0.01 * (0.84 - speed * 0.002) * grip_coef * fmax;
    if !on_ground {
        threshold *= 0.1;
    }
    let f = if drive < 0.0 { drive * 0.5 } else { drive };
    if f.abs() <= threshold {
        slip *= 0.99;
    } else {
        let rate = if slip <= 50.0 { 330.0 } else { 230.0 };
        slip += dt * (((f.abs() - threshold) + slip * 0.001) * rate / inertia);
    }
    if slip > 100.0 {
        return 100.0;
    }
    if slip < 0.9 {
        return 0.0;
    }
    slip *= 0.7;
    if slip < 1.0 { 0.0 } else { slip }
}

/// The centre split (0x5589a0): each axle's torque_pct, or with drive type 2 an offset moving 0.1 a step from the axle
/// whose tires slip more to the other, while that one still has some.
pub fn evo_centre_split(spec: &EvoVehicleSpec, offsets: &mut [f64; 2], split: &mut [f64; 2], slip: &[f64; 4]) {
    if spec.drive_type == 2.0 {
        let front = (slip[0] + slip[1]) * 0.5;
        let rear = (slip[2] + slip[3]) * 0.5;
        if (front - rear).abs() <= 0.0 {
            offsets[0] = 0.0;
            offsets[1] = 0.0;
        } else if front <= rear {
            if split[0] < 1.0 && split[1] > 0.0 {
                offsets[0] += 0.1;
                offsets[1] -= 0.1;
            }
        } else if split[0] > 0.0 && split[1] < 1.0 {
            offsets[0] -= 0.1;
            offsets[1] += 0.1;
        }
    } else {
        offsets[0] = 0.0;
        offsets[1] = 0.0;
    }
    split[0] = spec.torque_pct[0] + offsets[0];
    split[1] = spec.torque_pct[1] + offsets[1];
}

/// One axle's differential (0x5587c0), shares as [left, right]. Type 1 compares the two tires' longitudinal forces
/// this step and takes share from the one pulling more than 1% harder (either not pulling resets to 50/50); type 2
/// takes share from the tire whose slip exceeds the other's by more than 5 (otherwise 50/50); type 0 is open, 50/50.
pub fn evo_differential(
    kind: f64, shares: &mut [f64; 2], force_left: f64, force_right: f64, slip_left: f64, slip_right: f64,
) {
    if kind == 1.0 {
        if force_left <= 0.0 || force_right <= 0.0 {
            *shares = [0.5, 0.5];
            return;
        }
        if force_right * 1.01 < force_left {
            shares[0] = max(0.0, shares[0] - (force_left - force_right) / (force_right + force_left));
            shares[1] = 1.0 - shares[0];
        } else if force_left * 1.01 < force_right {
            shares[1] = max(0.0, shares[1] - (force_right - force_left) / (force_left + force_right));
            shares[0] = 1.0 - shares[1];
        }
        return;
    }
    if kind == 2.0 {
        let d = slip_left - slip_right;
        if d > 5.0 {
            shares[0] = max(0.0, shares[0] - d / (slip_right + slip_left));
            shares[1] = 1.0 - shares[0];
            return;
        }
        if -d > 5.0 {
            shares[1] = max(0.0, shares[1] + d / (slip_right + slip_left));
            shares[0] = 1.0 - shares[1];
            return;
        }
    }
    *shares = [0.5, 0.5];
}
