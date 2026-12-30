//! Simulation entry points. Shared world probes and contact integration follow MTM2.
use super::dynamics::{StepContext,tire_geometry,truck_weight,probe_contacts,integrate_orientation};
use super::simulation::Setup;
use crate::mtm2::constants::{difficulty, INV_G, TRUCK};
use crate::mtm2::math::{
    euler_to_matrix, hypot3, max, to_body, to_world,
};
use crate::mtm2::truck::contacts::{solve_hull_contacts, ContactResult};
use crate::mtm2::truck::object_support::{object_surface_value, tire_on_object};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::recovery::{helicopter_step, update_stuck};
use crate::mtm2::truck::state::Mtm2TruckState;
use crate::mtm2::truck::trick::{trick_damping};
use crate::mtm2::truck::water_drag::fluid_areas;
use crate::mtm2::world::ground::ground_weather_grip;
use crate::mtm2::world::surface::{cut_factor, surface_mu, surface_type};
const AREA: [f64; 3] = TRUCK.aero_area; // x, y, z
const CD: [f64; 3] = TRUCK.aero_cd; // x, y, z

fn dot(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn step_simulation(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ctx: &StepContext<'_>, dt: f64, setup: &Setup) -> ContactResult {
    let mut active=*setup;
    active.final_ratio*=setup.cheats.gearing();
    active.stall*=setup.cheats.stall_scale();
    step_vehicle(s,p,ctx,dt,&active,None)
}

// EVO keeps its native chassis and gearbox data. Only the local Simulation
// player uses the coupled contact and driveline solve.
pub fn step_sim_evo(s:&mut Mtm2TruckState,p:&crate::evo::EvoTruckParams,
    state:&mut crate::evo::EvoState,defaults:&Setup,ctx:&StepContext<'_>,dt:f64) -> ContactResult {
    use super::simulation::Differential::{Open,Limited};
    let e=&p.evo.spec;
    if !e.rear_steer {s.controls.rear_steer=0.;}
    s.controls.handbrake=state.handbrake;
    s.controls.simulation_drivetrain=true;
    let two=state.transfer==0 || e.drive_type==0.;
    state.final_ratio=e.final_drive*e.axle_ratio*if state.transfer==2 {e.xfr_low_ratio} else {1.};
    let mut cfg=Setup::default();
    cfg.cheats=defaults.cheats;
    cfg.cheats.diesel=false;
    cfg.cheats.five_speed=false;
    cfg.final_ratio=state.final_ratio;
    cfg.stall=(e.redline*0.4).clamp(1100.,3500.).min(e.redline);
    cfg.brake_bias=100.*(1.-p.evo.brake_balance.clamp(0.,1.));
    let total=e.torque_pct[0]+e.torque_pct[1];
    let front=if two {if e.torque_pct[0]>0. && e.torque_pct[1]<=0. {1.}else{0.}} else if e.missing_split {defaults.front_pct/100.} else if total>0. {(e.torque_pct[0]/total).clamp(0.,1.)} else {0.5};
    cfg.front_pct=100.*front;
    state.split=[front,1.-front];
    // Estimate limited slip clutch torque from available shaft torque. The files
    // give diff type and bias but no rated clutch torque. A disengaged centre
    // has zero coupling, including during a rear-only launch.
    let peak=e.torque_table.iter().copied().fold(0.0_f64,f64::max)*cfg.final_ratio;
    cfg.diff=[Open;3];
    for (a,i) in [(0,0),(1,2)] {
        let kind=e.slip_diff_type[a];
        if e.missing_diff[a] && state.split[a]>0. {
            cfg.diff[i]=defaults.diff[i];
            cfg.preload[i]=defaults.preload[i];
        } else if kind>0. {
            cfg.diff[i]=Limited;
            cfg.preload[i]=peak*state.split[a]*e.axle_bias[a].clamp(0.1,4.)*if kind==2. {0.30} else {0.12};
        }
    }
    if e.drive_type==2. && !two && front>0. && front<1. {
        cfg.diff[1]=Limited;
        let w=s.tires.map(|t|t.spin);
        let slip=((w[0]+w[1]-w[2]-w[3])*0.5).abs();
        cfg.preload[1]=peak*0.5*slip/(4.+slip);
    }
    step_vehicle(s,&p.base,ctx,dt,&cfg,Some(&p.evo))
}

fn step_vehicle(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ctx: &StepContext<'_>, dt: f64, setup: &Setup, evo:Option<&crate::evo::EvoParams>) -> ContactResult {
    s.wheel_torque = None;
    // In helicopter flight the helicopter carries the truck instead (§10.3).
    if s.heli_timer > 0.0 {
        helicopter_step(s, ctx.ground, dt);
        s.splash = false;
        return ContactResult::default();
    }
    let e = s.euler;
    euler_to_matrix(e[0], e[1], e[2], &mut s.matrix);
    let m = s.matrix;
    s.prev_matrix = m;
    for i in 0..4 {
        tire_geometry(s, p, i);
    }
        if let Some(e)=evo {
            let before=s.controls.gear;
            s.shift_seconds=(s.shift_seconds-dt).max(0.);
            if s.shift_seconds==0. || s.controls.shift_request!=0 {
                let mut spec_rpm=s.rpm;
                if spec_rpm>=e.spec.redline-1. {spec_rpm=e.spec.upshift_rpm.max(spec_rpm);}
                crate::evo::step_evo_gearbox(&mut s.controls,&e.spec,spec_rpm,s.bvel[2],setup.final_ratio,p.tire_radius_ft,p.auto_shift);
                if s.controls.gear==crate::mtm2::gear::PARK && s.bvel[2].abs()>=0.1 && before!=s.controls.gear {
                    s.controls.gear=before;
                    s.controls.brake_front=0.;s.controls.brake_rear=0.;
                }
                if before!=s.controls.gear {s.shift_seconds=0.15;}
            }
        } else {super::simulation::shift(s,p,setup,dt);}
    let c = s.controls;

    let w_lb = truck_weight(p);
    let mass = w_lb * INV_G;
    // The host's optional handling and another game's rules; none of them set is MTM2, to the bit.
    let rules = ctx.ground.rules();
    let grip_k = if !ctx.human && ctx.difficulty == difficulty::PROFESSIONAL && ctx.sonic_track {
        rules.and_then(|r| r.sonic_tire_cf).unwrap_or(2.0)
    } else {
        1.75
    };
    // Community Patch 4: computer trucks grip harder offline outside drag races (10.4). In drag races only its classic
    // drag AI grips harder: since beta 0.54 an offline drag on a classic world uses the new drag AI, with the player's
    // grip; online and on a version 6 world the classic one still runs.
    let ai_grip = if !ctx.human && !ctx.drag_mode && !ctx.online { rules.and_then(|r| r.ai_grip).unwrap_or(1.0) } else { 1.0 };
    let drag_grip = if !ctx.human && ctx.drag_mode && (ctx.online || ctx.v6_world) { rules.and_then(|r| r.drag_cpu_grip).unwrap_or(1.0) } else { 1.0 };
    let speed = hypot3(s.bvel[0], s.bvel[1], s.bvel[2]);
    let surface_at_point = rules.is_some_and(|r| r.surface_at_point == Some(true));

    // Gravity and drag, body axes (§14.7).
    let mut force = [-w_lb * m[3], -w_lb * m[4], -w_lb * m[5]];
    let mut drag = [0.0; 3];
    let fluid = fluid_areas(s, p, ctx.ground);
    s.splash = fluid.splash;
    for k in 0..3 {
        let v = s.bvel[k];
        drag[k] = -fluid.rho_a[k] * (v * v.abs() * evo.map_or(CD[k],|e|[e.spec.cy,e.spec.cl,e.spec.cd][k]) * 0.5);
        force[k] += drag[k];
    }

    // Tires (§14.3-§14.6).
    let weather = ground_weather_grip(ctx.ground);
    let pos = s.pos;
    for i in 0..4 {
        let axle_idx = if i < 2 { 0 } else { 1 };
        let (k, damper) = (p.spring[axle_idx], p.damper[axle_idx]);
        let t = &mut s.tires[i];
        t.load = k * t.compression;
        // Simulation: use the same supported load for both the friction
        // budget and contact normal. A rebounding wheel can be unloaded
        // while the spring is still compressed.
        t.load=max(0.,t.load-damper*t.extension_rate);
        if t.on_ground {
            let n_load = t.load * (t.normal[0] * m[1] + t.normal[1] * m[4] + t.normal[2] * m[7]);
            let w = to_world(&m, t.hub[0], t.hub[1], t.hub[2]);
            // CP4 reads the surface at the tire's bottom, so a lake under a tire on a prop is not water (10.3).
            let y = if surface_at_point { pos[1] + w[1] - p.tire_radius_ft } else { pos[1] + w[1] + 100.0 };
            let g = ctx.ground;
            let (x, z) = (pos[0] + w[0], pos[2] + w[2]);
            t.surface = g.tire_surface(x, y, z).unwrap_or_else(|| g.surface(x, y, z));
            if ctx.dry_on_objects && tire_on_object(t.support_source, g.ramps(), x, z) {
                t.surface = object_surface_value(t.surface);
            }
            let ty = surface_type(t.surface);
            t.mu = if let Some(e)=evo {
                e.spec.tire_cf[i]*e.tire_cf_modifier*crate::evo::evo_surface_mu(ty)*weather*crate::evo::evo_tread_factor(ty,e.tread)
            } else {grip_k * surface_mu(ty) * weather * cut_factor(ty, p.tire_cut) * ai_grip};
            t.grip = t.mu * n_load * drag_grip;
        } else {
            t.grip = 0.0;
            t.surface = -1;
        }
        t.lateral = 0.0;
    }

    let reaction;
    // Use the same support force for predicting slip and integrating the body.
    let normal_forces = std::array::from_fn::<_,4,_>(|i| {
        let t = &s.tires[i];
        let n = t.normal;
        // CP4 beta 0.54 hotfix 4 (meshFullSupport): on a surface model the whole load, so a loop's wall and roof hold the tire.
        let full_support = rules.and_then(|r| r.triangles.as_ref()).is_some_and(|tr| tr.mesh_full_support)
            && t.support_source == Some(3)
            && t.support_surface;
        let lw = to_world(&m, 0.0, t.load * if full_support { 1.0 } else { n[1] }, 0.0);
        let s1 = dot(&n, &lw);
        let nb = to_body(&m, n[0] * s1, n[1] * s1, n[2] * s1);
        nb
    });
    let ground_f = {
        // Predict free body translation under gravity and normal loads before
        // solving friction. A stationary tire can then resist downhill motion
        // within the same step instead of chasing last frame's slip.
        let mut free = force;
        for normal in normal_forces {
            for k in 0..3 { free[k]+=normal[k]; }
        }
        let measured = std::array::from_fn::<_,4,_>(|i|s.tires[i].velocity);
        let [roll,pitch,_]=s.rates;
        for t in &mut s.tires {
            if !t.on_ground {continue;}
            let [x,y,z]=t.hub;
            t.velocity[0]-=roll*y;
            t.velocity[1]+=roll*x-pitch*z;
            t.velocity[2]+=pitch*y;
            for k in 0..3 { t.velocity[k]+=free[k]*dt/mass; }
        }
        let (forces,moment) = super::simulation::solve_vehicle(s,p,&m,setup,dt,evo);
        for (t,v) in s.tires.iter_mut().zip(measured) { t.velocity=v; }
        reaction=moment;
        forces
    };

    // Tire forces into body axes (§14.6).
    let mut tire_sum = [0.0; 3];
    for i in 0..4 {
        let t = &mut s.tires[i];
        let [fx, _, fz] = ground_f[i];
        // Transpose the velocity projection used by tire_frame so the
        // tangential force does precisely the work implied by wheel slip.
        let tangent_sign = -1.;
        let fb = [t.roll_g.cos() * fx, tangent_sign * (t.roll_g.sin() * fx + t.pitch_g.sin() * fz), t.pitch_g.cos() * fz];

        let nb = normal_forces[i];
        t.force = [fb[0] + nb[0], fb[1] + nb[1], fb[2] + nb[2]];
        for k in 0..3 {
            tire_sum[k] += t.force[k];
        }
    }

    // Aero damping (§14.7).
    let mut qbar = speed * speed * 0.0011885;
    if qbar < 26.74125 {
        qbar = 26.74125;
    }
    let l = p.hubs[0][2] * 2.0;
    let [p_roll, q_pitch, r_yaw] = s.rates;
    let aloft = s.tires.iter().all(|t| !t.on_ground);
    let trick = None;
    let [rot_damp, yaw_damp] = trick_damping(trick.as_ref(), aloft);
    let area=evo.map_or(AREA,|e| e.spec.ref_area);
    let [roll_c,pitch_c,yaw_c]=evo.map_or([-0.2,-0.2,-0.4],|e|[e.spec.clp,e.spec.cmq,e.spec.cnr]);
    let mut moment = [
        pitch_c * q_pitch * area[1] * l * qbar * rot_damp,
        // Stock damping floors dynamic pressure at 150 ft/s even at
        // parking speed. Simulation uses the actual airspeed for yaw.
        yaw_c * r_yaw * area[0] * l * (speed * speed * 0.0011885) * yaw_damp,
        roll_c * p_roll * area[0] * l * qbar * rot_damp,
    ];

    // Hull contacts (§14.12), from gravity and drag so far.
    let contacts = solve_hull_contacts(s, &p.inertia, ctx.ground, &force, mass, w_lb, dt, None);

    // Sums (§14.8), with the pair forces of the last pair tests (§14.17).
    for k in 0..3 {
        force[k] += contacts.force[k] + tire_sum[k] + s.ext_force[k];
    }
    let f_mag = hypot3(force[0], force[1], force[2]);
    if f_mag > 500000.0 {
        let sc = 500000.0 / f_mag;
        for fk in force.iter_mut() {
            *fk *= sc;
        }
    }
    let cg = p.cg_offset;
    // Drag at the body origin, about the CG.
    moment[0] += cg[2] * drag[1] - cg[1] * drag[2];
    moment[1] += cg[0] * drag[2] - cg[2] * drag[0];
    moment[2] += cg[1] * drag[0] - cg[0] * drag[1];
    for k in 0..3 {
        moment[k] += contacts.moment[k] + s.ext_moment[k];
    }
    s.ext_force = [0.0; 3];
    s.ext_moment = [0.0; 3];
    for i in 0..4 {
        let t = &s.tires[i];
        let [fx, fy, fz] = t.force;
        let [hx, hy, hz] = t.hub;
        let travel = if p.independent {hy} else {s.axles[if i < 2 { 0 } else { 1 }].travel};
        moment[0] += (hy - cg[1]) * fz - fy * (hz - cg[2]);
        moment[1] += fx * (hz - cg[2]) - fz * (hx - cg[0]);
        moment[2] += fy * (hx - cg[0]) - fx * (travel - cg[1]);
    }
    moment[0] += reaction;
    moment[0] += s.impulse_moment / dt;
    s.impulse_moment = 0.0;
    // Optional: the pedals pitch the truck in the air, throttle nose up (a negative pitch moment), brakes nose down.

    // Integration (§14.9): rates and velocity first, then position and orientation.
    let [i1, i2, i3] = p.inertia; // roll (z), pitch (x), yaw (y)
    let clamp13 = |v: f64| v.clamp(-13.0, 13.0);
    let q_dot = clamp13(((i3 - i1) / i2) * r_yaw * p_roll + moment[0] / i2);
    let p_dot = clamp13(((i2 - i3) / i1) * r_yaw * q_pitch + moment[2] / i1);
    let r_dot = clamp13(((i1 - i2) / i3) * q_pitch * p_roll + moment[1] / i3);
    let [vx, vy, vz] = s.bvel;
    let ax = p_roll * vy - r_yaw * vz + force[0] / mass;
    let ay = q_pitch * vz - p_roll * vx + force[1] / mass;
    let az = r_yaw * vx - q_pitch * vy + force[2] / mass;
    s.rates[0] += p_dot * dt;
    s.rates[1] += q_dot * dt;
    s.rates[2] += r_dot * dt;
    s.bvel[0] += ax * dt;
    s.bvel[1] += ay * dt;
    s.bvel[2] += az * dt;
    // The forward acceleration the autopilot's time estimate counts on (+0x8c4, §14.24).
    s.ap.accel = az;

    let mut ivel = to_world(&m, s.bvel[0], s.bvel[1], s.bvel[2]);
    let iv = hypot3(ivel[0], ivel[1], ivel[2]);
    // Collision rays start from here (§14.14); kept before the stuck checks, as in the game.
    s.prev_pos = s.pos;
    let mut at_rest = iv < 0.1 || (iv < 0.5 && contacts.count >= 3);
    // Let the EVO springs reach equilibrium before sleeping the body.
    if evo.is_some() {at_rest = iv < 0.002 && s.rates.iter().all(|x|x.abs()<0.001) && s.tires.iter().all(|t|t.on_ground);}
    // CP4 freezes a truck at rest only with enough ground contacts, wheels down plus hull contacts (+0x890, 10.3).
    if let (true, Some(need)) = (at_rest, rules.and_then(|r| r.rest_needs_contacts)) {
        let down = s.tires.iter().filter(|t| t.on_ground).count() as f64;
        at_rest = down + s.contact_count as f64 >= need;
    }
    // Static sleep must not erase a real drive impulse smaller than the
    // stock velocity threshold, especially at high tick rates on ice.
    if (c.gear == crate::mtm2::gear::REVERSE || c.gear >= crate::mtm2::gear::FIRST) && c.throttle > 0.0 && !c.handbrake
        && c.brake_front == 0.0 && c.brake_rear == 0.0 {
        at_rest = false;
    }
    if at_rest {
        s.bvel = [0.0; 3];
        s.rates = [0.0; 3];
        ivel = [0.0; 3];
    }
    // The stuck checks (§10.3); a reset or lift-off keeps this step's move, as in the game.
    if let Some(rc) = &ctx.recovery {
        update_stuck(s, p, ctx.ground, rc, iv, contacts.count, at_rest, dt);
    }
    for k in 0..3 {
        s.pos[k] += ivel[k] * dt;
    }
    integrate_orientation(&s.rates, &mut s.euler, &mut s.matrix, dt);

    for i in 0..4 {
        tire_geometry(s, p, i);
    }
    probe_contacts(s, p, ctx.ground);
    contacts
}
