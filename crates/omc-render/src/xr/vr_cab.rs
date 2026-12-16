//! VR cab meshes (modelled roll-cage + dashboard + working steering wheel & dial needles, and
//! stock 4-panel cockpit box), ported from OpenMTM2 `src/render/xr/vr-cab.js` and `vr-panels.js`.

use crate::xr::overlay::{QuadVertex, SolidVertex};
use crate::xr::XrCabRender;
use glam::{Mat4, Quat, Vec3};
use omc_rules::vr::cab::{
    needle_degrees, panel_box, roll_cage_tubes, wheel_turn, CAB_SCALE, COWL_AHEAD_FT, PANEL_HALF_FT, PANEL_W, SHIFT_LIGHT_RPM,
    SPEEDOMETER_MAX_MPH, STOCK_SPEEDO, STOCK_TACH, TACHOMETER_MAX_RPM,
};
use std::f32::consts::TAU;

/// Board IDs reserved for the stock 4-panel VR cab textures (`front, right, back, left`).
pub const STOCK_PANEL_IDS: [u32; 4] = [100, 101, 102, 103];

/// Appends a shaded hexagonal cylinder between `a` and `b` of radius `r`.
fn push_tube(out: &mut Vec<SolidVertex>, a: Vec3, b: Vec3, r: f32, base: [f32; 3], highlight: [f32; 3]) {
    let dir = b - a;
    let len = dir.length();
    if len < 1e-4 {
        return;
    }
    let axis = dir / len;
    let ref_v = if axis.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let u = axis.cross(ref_v).normalize();
    let v = axis.cross(u);
    let segs = 8usize;
    for i in 0..segs {
        let t0 = (i as f32 / segs as f32) * TAU;
        let t1 = ((i + 1) as f32 / segs as f32) * TAU;
        let n0 = u * t0.cos() + v * t0.sin();
        let n1 = u * t1.cos() + v * t1.sin();
        // Bake a gentle top-front sheen matching docs/VR.md "The port's own".
        let shade = |n: Vec3| {
            let k = (n.y * 0.45 + n.z * 0.55 + 0.5).clamp(0.0, 1.0);
            [
                base[0] + (highlight[0] - base[0]) * k,
                base[1] + (highlight[1] - base[1]) * k,
                base[2] + (highlight[2] - base[2]) * k,
                1.0,
            ]
        };
        let c0 = shade(n0);
        let c1 = shade(n1);
        let a0 = a + n0 * r;
        let a1 = a + n1 * r;
        let b0 = b + n0 * r;
        let b1 = b + n1 * r;
        out.extend_from_slice(&[
            SolidVertex { pos: a0.to_array(), color: c0 },
            SolidVertex { pos: a1.to_array(), color: c1 },
            SolidVertex { pos: b1.to_array(), color: c1 },
            SolidVertex { pos: a0.to_array(), color: c0 },
            SolidVertex { pos: b1.to_array(), color: c1 },
            SolidVertex { pos: b0.to_array(), color: c0 },
        ]);
    }
}

fn push_quad_solid(out: &mut Vec<SolidVertex>, p00: Vec3, p10: Vec3, p11: Vec3, p01: Vec3, color: [f32; 4]) {
    out.extend_from_slice(&[
        SolidVertex { pos: p00.to_array(), color },
        SolidVertex { pos: p01.to_array(), color },
        SolidVertex { pos: p10.to_array(), color },
        SolidVertex { pos: p10.to_array(), color },
        SolidVertex { pos: p01.to_array(), color },
        SolidVertex { pos: p11.to_array(), color },
    ]);
}

fn push_disc(out: &mut Vec<SolidVertex>, center: Vec3, radius: f32, segs: usize, color: [f32; 4]) {
    for i in 0..segs {
        let a0 = (i as f32 / segs as f32) * TAU;
        let a1 = ((i + 1) as f32 / segs as f32) * TAU;
        out.push(SolidVertex { pos: center.to_array(), color });
        out.push(SolidVertex { pos: (center + Vec3::new(a0.cos() * radius, a0.sin() * radius, 0.0)).to_array(), color });
        out.push(SolidVertex { pos: (center + Vec3::new(a1.cos() * radius, a1.sin() * radius, 0.0)).to_array(), color });
    }
}

/// Builds the modelled roll-cage cab geometry in cab-local scene feet (origin at driver's base eyes,
/// x right, y up, -z ahead). Returns `(world_matrix, vertices)`.
pub fn build_modelled_cab(cab: &XrCabRender) -> (Mat4, Vec<SolidVertex>) {
    let truck = Mat4::from_cols_array(&cab.truck_matrix);
    let model = truck * Mat4::from_translation(Vec3::from(cab.base_eye_scene));
    let mut verts = Vec::with_capacity(2048);
    let dim = cab.light.clamp(0.15, 1.0);
    let d3 = |c: [f32; 3]| [c[0] * dim, c[1] * dim, c[2] * dim];
    let d4 = |c: [f32; 3]| [c[0] * dim, c[1] * dim, c[2] * dim, 1.0];

    // 1. Roll-cage tubes.
    for t in roll_cage_tubes() {
        let (base, hi) = match t.material {
            1 => (d3([0.36, 0.38, 0.42]), d3([0.78, 0.80, 0.84])), // bright steel
            2 => (d3([0.05, 0.05, 0.06]), d3([0.16, 0.16, 0.18])), // black foam padding
            _ => (d3([0.07, 0.07, 0.08]), d3([0.24, 0.25, 0.28])), // painted black steel
        };
        push_tube(&mut verts, Vec3::from(t.a), Vec3::from(t.b), t.radius, base, hi);
    }

    let s = CAB_SCALE as f32;

    // 2. Floor, firewall, lower side walls, cowl deck, and bucket seat.
    let floor_col = d4([0.06, 0.07, 0.08]);
    let wall_col = d4([0.09, 0.10, 0.12]);
    let cowl_col = d4([0.12, 0.13, 0.15]);
    let seat_col = d4([0.08, 0.08, 0.09]);
    let roof_col = d4([0.18, 0.18, 0.20]);

    // Floor 3.4 ft under eyes.
    let fy = -3.4;
    push_quad_solid(&mut verts, Vec3::new(-1.8 * s, fy, -1.6 * s), Vec3::new(1.8 * s, fy, -1.6 * s), Vec3::new(1.8 * s, fy, 1.1 * s), Vec3::new(-1.8 * s, fy, 1.1 * s), floor_col);
    // Firewall & dash backing.
    push_quad_solid(&mut verts, Vec3::new(-1.7 * s, -0.42 * s, -1.45 * s), Vec3::new(1.7 * s, -0.42 * s, -1.45 * s), Vec3::new(1.7 * s, fy, -1.45 * s), Vec3::new(-1.7 * s, fy, -1.45 * s), wall_col);
    // Cowl deck extending from firewall top out to the hood (`cabFit`).
    let hw = cab.fit.half_width as f32;
    let cowl_y = cab.fit.cowl as f32;
    let cowl_z = -(COWL_AHEAD_FT as f32);
    push_quad_solid(&mut verts, Vec3::new(-hw, cowl_y, cowl_z), Vec3::new(hw, cowl_y, cowl_z), Vec3::new(1.7 * s, -0.42 * s, -1.45 * s), Vec3::new(-1.7 * s, -0.42 * s, -1.45 * s), cowl_col);
    // Lower side walls.
    push_quad_solid(&mut verts, Vec3::new(-0.97 * s, -0.38 * s, -0.75 * s), Vec3::new(-0.97 * s, -0.38 * s, 1.0 * s), Vec3::new(-0.97 * s, fy, 1.0 * s), Vec3::new(-0.97 * s, fy, -0.75 * s), wall_col);
    push_quad_solid(&mut verts, Vec3::new(0.97 * s, -0.38 * s, 1.0 * s), Vec3::new(0.97 * s, -0.38 * s, -0.75 * s), Vec3::new(0.97 * s, fy, -0.75 * s), Vec3::new(0.97 * s, fy, 1.0 * s), wall_col);
    // Rear lower wall.
    push_quad_solid(&mut verts, Vec3::new(-1.0 * s, -0.42 * s, 1.0 * s), Vec3::new(1.0 * s, -0.42 * s, 1.0 * s), Vec3::new(1.0 * s, fy, 1.0 * s), Vec3::new(-1.0 * s, fy, 1.0 * s), wall_col);
    // Headliner overhead.
    push_quad_solid(&mut verts, Vec3::new(-0.94 * s, 0.78 * s, -0.96 * s), Vec3::new(0.94 * s, 0.78 * s, -0.96 * s), Vec3::new(0.94 * s, 0.78 * s, 0.96 * s), Vec3::new(-0.94 * s, 0.78 * s, 0.96 * s), roof_col);
    // Plain bucket seat back & cushion below driver.
    push_quad_solid(&mut verts, Vec3::new(-0.65, -1.05, 0.60), Vec3::new(0.65, -1.05, 0.60), Vec3::new(0.65, -2.35, 0.45), Vec3::new(-0.65, -2.35, 0.45), seat_col);
    push_quad_solid(&mut verts, Vec3::new(-0.65, -2.35, -0.45), Vec3::new(0.65, -2.35, -0.45), Vec3::new(0.65, -2.35, 0.50), Vec3::new(-0.65, -2.35, 0.50), seat_col);

    // 3. Speedometer & tachometer dials with live needles (self-lit, not dimmed by weather).
    let draw_dial = |verts: &mut Vec<SolidVertex>, center: Vec3, radius: f32, needle_deg: f64| {
        push_disc(verts, center - Vec3::new(0.0, 0.0, 0.01), radius * 1.12, 16, d4([0.22, 0.24, 0.28]));
        push_disc(verts, center, radius, 16, [0.04, 0.05, 0.06, 1.0]);
        // Tick marks around the rim.
        for k in 0..10 {
            let ang = (-215.0f32 + k as f32 * 28.0).to_radians();
            let a = center + Vec3::new(ang.sin() * radius * 0.76, ang.cos() * radius * 0.76, 0.008);
            let b = center + Vec3::new(ang.sin() * radius * 0.92, ang.cos() * radius * 0.92, 0.008);
            push_tube(verts, a, b, 0.006, [0.85, 0.85, 0.85], [1.0, 1.0, 1.0]);
        }
        // Live needle (clockwise from 12 o'clock).
        let rad = (needle_deg as f32).to_radians();
        let tip = center + Vec3::new(rad.sin() * radius * 0.84, rad.cos() * radius * 0.84, 0.015);
        push_tube(verts, center + Vec3::new(0.0, 0.0, 0.015), tip, 0.011, [0.95, 0.22, 0.12], [1.0, 0.45, 0.2]);
        push_disc(verts, center + Vec3::new(0.0, 0.0, 0.018), radius * 0.13, 10, [0.85, 0.85, 0.85, 1.0]);
    };

    let speedo_deg = needle_degrees(&STOCK_SPEEDO, cab.speed_mph as f64, SPEEDOMETER_MAX_MPH);
    let tach_deg = needle_degrees(&STOCK_TACH, cab.rpm as f64, TACHOMETER_MAX_RPM);
    draw_dial(&mut verts, Vec3::new(-0.76 * s, -0.36 * s, -1.10 * s), 0.24 * s, speedo_deg);
    draw_dial(&mut verts, Vec3::new(0.52 * s, -0.30 * s, -1.10 * s), 0.21 * s, tach_deg);

    // Shift light on the tachometer rim.
    let shift_lit = cab.rpm as f64 >= SHIFT_LIGHT_RPM;
    let lamp_col = if shift_lit { [1.0, 0.78, 0.12, 1.0] } else { d4([0.20, 0.16, 0.06]) };
    push_disc(&mut verts, Vec3::new(0.30 * s, -0.13 * s, -1.09 * s), 0.055 * s, 12, lamp_col);

    // Gear indicator dots (P R N 1 2 3) under dash centre.
    let active_gear = (cab.gear - 1).clamp(0, 5) as usize;
    for i in 0..6 {
        let gx = (-0.175 + i as f32 * 0.07) * s;
        let col = if i == active_gear { [1.0, 0.20, 0.12, 1.0] } else { d4([0.28, 0.28, 0.30]) };
        push_disc(&mut verts, Vec3::new(gx, -0.78 * s, -1.09 * s), 0.022 * s, 8, col);
    }

    // 4. Steering wheel (foam rim, 3 silver spokes, domed hub), turning with truck steering.
    let wheel_center = Vec3::new(0.0, -0.82 * s, -0.79 * s);
    let wheel_r = 0.56 * s;
    let turn = -(wheel_turn(cab.steer_rad as f64, cab.steer_lock_rad as f64) as f32);
    let rim_segs = 20usize;
    let rim_base = d3([0.07, 0.07, 0.08]);
    let rim_hi = d3([0.22, 0.22, 0.24]);
    let spoke_base = d3([0.45, 0.47, 0.50]);
    let spoke_hi = d3([0.82, 0.84, 0.88]);
    let rot_w = |ang: f32| wheel_center + Vec3::new((ang + turn).cos() * wheel_r, (ang + turn).sin() * wheel_r, 0.0);
    for i in 0..rim_segs {
        let a0 = (i as f32 / rim_segs as f32) * TAU;
        let a1 = ((i + 1) as f32 / rim_segs as f32) * TAU;
        push_tube(&mut verts, rot_w(a0), rot_w(a1), 0.042 * s, rim_base, rim_hi);
    }
    for deg in [0.0f32, 180.0, 270.0] {
        push_tube(&mut verts, wheel_center, rot_w(deg.to_radians()), 0.028 * s, spoke_base, spoke_hi);
    }
    push_disc(&mut verts, wheel_center + Vec3::new(0.0, 0.0, 0.02), 0.12 * s, 12, d4([0.14, 0.14, 0.16]));
    // Steering column shaft back to firewall.
    push_tube(&mut verts, wheel_center - Vec3::new(0.0, 0.0, 0.03), Vec3::new(0.0, -0.88 * s, -1.45 * s), 0.055 * s, d3([0.10, 0.10, 0.12]), d3([0.25, 0.25, 0.28]));

    (model, verts)
}

/// Builds the 4 sides of the stock cockpit box (`panelBox`) in seat-local scene feet.
/// Returns `(board_id, vertices)` for front, right, back, left.
pub fn build_stock_panel_quads() -> [(u32, [QuadVertex; 6]); 4] {
    let b = panel_box(PANEL_HALF_FT);
    let make_side = |id: u32, side: omc_rules::vr::cab::PanelSide| {
        let rot = Quat::from_rotation_y(side.rotation_y as f32);
        let center = Vec3::new(side.position[0] as f32, side.position[1] as f32, side.position[2] as f32);
        let hw = side.width as f32 * 0.5;
        let hh = side.height as f32 * 0.5;
        let u0 = (side.columns[0] / PANEL_W) as f32;
        let u1 = (side.columns[1] / PANEL_W) as f32;
        let p00 = center + rot * Vec3::new(-hw, hh, 0.0);
        let p10 = center + rot * Vec3::new(hw, hh, 0.0);
        let p11 = center + rot * Vec3::new(hw, -hh, 0.0);
        let p01 = center + rot * Vec3::new(-hw, -hh, 0.0);
        (
            id,
            [
                QuadVertex { pos: p00.to_array(), uv: [u0, 0.0] },
                QuadVertex { pos: p01.to_array(), uv: [u0, 1.0] },
                QuadVertex { pos: p10.to_array(), uv: [u1, 0.0] },
                QuadVertex { pos: p10.to_array(), uv: [u1, 0.0] },
                QuadVertex { pos: p01.to_array(), uv: [u0, 1.0] },
                QuadVertex { pos: p11.to_array(), uv: [u1, 1.0] },
            ],
        )
    };
    [
        make_side(STOCK_PANEL_IDS[0], b.front),
        make_side(STOCK_PANEL_IDS[1], b.right),
        make_side(STOCK_PANEL_IDS[2], b.back),
        make_side(STOCK_PANEL_IDS[3], b.left),
    ]
}
