//! 4x4 Evolution's and MTM1's tire debris thrown in a race (OpenMTM2 `src/render/evo-particles.js`
//! `createEvoParticles` `update`, `src/render/mtm1-particles.js` `createMtm1Particles` `update`, wired as
//! `src/ui/screens/race.js` wires them): "Evo particles" on a 4x4 Evolution track, beside the dust, and "MTM1
//! particles" in place of the dust, the spray and the tracks (race.js `effectFlags`). The rules are omc-rules
//! `evo_particles` and `mtm1_particles`; omc-render's `tire_debris` draws what `out` holds.

use crate::race_effects::{Flags, RaceFrame, Random};
use omc_render::tire_debris::{DebrisFrame, DebrisPoint, MarkVertex, SquareVertex, CELLS, MARK_STEPS, MARK_VERTICES};
use omc_rules::evo_particles as evo;
use omc_rules::mtm1_particles as m1;
use std::collections::HashMap;

/// The Effects flags of a race (race.js `effectFlags`): with "MTM1 particles" no dust, tracks nor spray.
pub fn race_flags(s: &omc_rules::settings::Settings) -> Flags {
    let f = Flags::of(s);
    if s.mtm1_particles {
        Flags { dust: 0, tracks: false, splash: false, ..f }
    } else {
        f
    }
}

/// Which debris a race throws (race.js): MTM1's with its switch, else 4x4 Evolution's on its tracks with its switch.
pub fn wanted(s: &omc_rules::settings::Settings, evo_track: bool) -> (bool, bool) {
    let mtm1 = s.mtm1_particles;
    (!mtm1 && evo_track && s.evo_particles, mtm1)
}

/// The ground's art the debris takes its colour from (`groundTexel`): the atlas's texels, its layout, the `.CLR` words.
pub struct GroundArt {
    pub rgba: Vec<u8>,
    pub layout: m1::AtlasLayout,
    pub clr: std::sync::Arc<Vec<u16>>,
}

impl GroundArt {
    fn texel(&self, x: f64, z: f64, world_ft: f64) -> Option<[u8; 3]> {
        m1::ground_texel(&self.rgba, self.layout, &self.clr, x, z, world_ft)
    }
}

/// Nothing is drawn nearer the eye than this, feet (evo-particles.js `NEAREST_FT`).
const NEAREST_FT: f64 = 2.5;
const CORNERS: [[f64; 2]; 4] = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
/// The tire's width, feet: its three throwing points stand across it (mtm1-particles.js `TIRE_WIDTH`).
const TIRE_WIDTH: f64 = 4.0;

struct Evo {
    pool: evo::Pool,
    leaves: evo::LeafPool,
    gates: Vec<Option<[evo::TireGates; 4]>>,
    clock: f64,
}

#[derive(Default, Clone)]
struct M1Truck {
    timer: f64,
    last: [Option<[f64; 3]>; 4],
    centre: Option<[f64; 3]>,
    speed: f64,
}

struct Mtm1 {
    pool: m1::ParticlePool,
    marks: m1::GroundMarks,
    trucks: Vec<M1Truck>,
    /// Each marked cell's layer in the marks' texture and its grid over the ground (scene feet, unshifted).
    cells: HashMap<usize, (u32, [MarkVertex; MARK_VERTICES])>,
    free: Vec<u32>,
}

/// A race's debris.
pub struct TireDebris {
    evo: Option<Evo>,
    mtm1: Option<Mtm1>,
    art: Option<GroundArt>,
    world_ft: f64,
    water_ft: Option<f64>,
    autumn: bool,
    rng: Random,
    pub out: DebrisFrame,
}

fn srgb(c: [f64; 3]) -> [f32; 3] {
    c.map(|v| omc_render::fog::srgb_to_linear(v as f32))
}

/// The copy of `v` nearest `to` in a world `w` wide.
fn nearest(v: f64, to: f64, w: f64) -> f64 {
    v + ((to - v) / w).round() * w
}

impl TireDebris {
    pub fn new(evo_on: bool, mtm1_on: bool, art: Option<GroundArt>, world_ft: f64, water_ft: Option<f64>, autumn: bool, seed: u64) -> TireDebris {
        TireDebris {
            evo: evo_on.then(|| Evo { pool: evo::Pool::new(evo::POOL_SIZE), leaves: evo::LeafPool::default(), gates: Vec::new(), clock: 0.0 }),
            mtm1: mtm1_on.then(|| Mtm1 { pool: m1::ParticlePool::default(), marks: m1::GroundMarks::new(world_ft), trucks: Vec::new(), cells: HashMap::new(), free: (0..CELLS as u32).rev().collect() }),
            art,
            world_ft,
            water_ft,
            autumn,
            rng: Random::seeded(seed),
            out: DebrisFrame::default(),
        }
    }

    /// One frame of a race (race.js `evoParticles.update`, `mtm1Particles.update`): `ground(x, z)` the drawn ground's
    /// height, `view_height` the picture's height in pixels.
    pub fn frame(&mut self, f: &RaceFrame, dt: f64, ground: &dyn Fn(f64, f64) -> f64, view_height: u32) {
        let trucks = crate::race_effects::trucks_in(f);
        let eye = f.camera.position;
        let world_ft = self.world_ft;
        let Self { evo, mtm1, art, rng, out, water_ft, autumn, .. } = self;
        let mut random = || rng.next();
        if let Some(e) = evo.as_mut() {
            e.clock += dt;
            let ticks = (e.clock / evo::EMIT_TICK_S).floor();
            e.clock -= ticks * evo::EMIT_TICK_S;
            let ticks = (ticks as usize).min(2);
            e.gates.resize(trucks.len(), None);
            for (i, t) in trucks.iter().enumerate() {
                let (Some(t), Some(sound)) = (t, f.sim.sounds.get(i)) else { continue };
                let gates = e.gates[i].get_or_insert_with(|| std::array::from_fn(|_| evo::tire_gates(&mut random)));
                let h = t.hubs;
                let (mut fx, mut fz) = (h[0][0] + h[1][0] - h[2][0] - h[3][0], h[0][2] + h[1][2] - h[2][2] - h[3][2]);
                let len = fx.hypot(fz);
                let len = if len > 0.0 { len } else { 1.0 };
                fx /= len;
                fz /= len;
                let back = [-fx, 0.0, -fz];
                let speed = f.sim.trucks.get(i).map_or(0.0, |s| s.speed.abs());
                for _ in 0..ticks {
                    for (k, tire) in sound.tires.iter().enumerate() {
                        let hub = h[k];
                        let at = [hub[0], ground(hub[0], hub[2]), hub[2]];
                        if !tire.on_ground || hub[1] - t.radius - at[1] > 0.5 {
                            continue;
                        }
                        let ty = tire.surface.div_euclid(100);
                        let state = evo::TireState { spin: tire.spin, slip: tire.slip, v_lat: tire.v_lat };
                        let (spin, slide) = evo::step_gates(&mut gates[k], evo::EMIT_TICK_S, state, &mut random);
                        if spin || slide {
                            if let Some(kind) = evo::particle_kind(ty, &mut random) {
                                let strength = evo::burst_strength(tire.slip, tire.v_lat);
                                let snow = kind == evo::kind::SNOW;
                                let texel = if snow { [255, 255, 255] } else { art.as_ref().and_then(|a| a.texel(at[0], at[2], world_ft)).unwrap_or([80, 55, 0]) };
                                let light = if snow || random() < 0.5 { 1.0 } else { 0.75 };
                                let colour = texel.map(|v| v as f64 / 255.0 * light);
                                for _ in 0..evo::burst_count(kind) {
                                    let from = [at[0] + (random() - 0.5) * 0.5, at[1] + 0.2, at[2] + (random() - 0.5) * 0.5];
                                    let vel = evo::burst_velocity(back, strength, &mut random);
                                    let side = evo::particle_size(kind, &mut random);
                                    e.pool.add(from, vel, colour, side, kind, evo::LIFE_S, &mut random);
                                }
                            }
                        }
                        // Leaves from a tire over the water, half a foot aside; none from Cement.
                        if *autumn && speed > 15.0 && ty != 1 && water_ft.is_none_or(|w| at[1] > w) {
                            for _ in 0..evo::LEAVES_PER_TICK {
                                let tone = evo::LEAF_COLOURS[((random() * evo::LEAF_COLOURS.len() as f64) as usize).min(evo::LEAF_COLOURS.len() - 1)];
                                if !e.leaves.add([at[0] + 0.5, at[1], at[2]], tone.map(|v| v as f64 / 255.0), speed, &mut random) {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            e.pool.step(dt, ground);
            e.leaves.step(dt, ground);
            // Squares facing the camera, turned in the view by their angle, at the copy nearest the eye.
            let fwd = f.camera.forward;
            let up0 = f.camera.up;
            let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
            let norm = |a: [f64; 3]| {
                let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
                if l > 0.0 { a.map(|v| v / l) } else { a }
            };
            // Scene axes (z mirrored).
            let (fwd_s, up_s) = ([fwd[0], fwd[1], -fwd[2]], [up0[0], up0[1], -up0[2]]);
            let right = norm(cross(fwd_s, up_s));
            let up = norm(cross(right, fwd_s));
            out.squares.clear();
            for (list, leaf) in [(&e.pool.particles, 0.0), (&e.leaves.particles, 1.0)] {
                for p in list.iter().filter(|p| p.life > 0.0) {
                    let d2 = (p.pos[0] - eye[0]).powi(2) + (p.pos[1] - eye[1]).powi(2) + (p.pos[2] - eye[2]).powi(2);
                    if d2 < NEAREST_FT * NEAREST_FT {
                        continue;
                    }
                    let (x, y, z) = (nearest(p.pos[0], eye[0], world_ft), p.pos[1], -nearest(p.pos[2], eye[2], world_ft));
                    let s = p.size * 0.5;
                    let (ca, sa) = (p.angle.cos() * s, p.angle.sin() * s);
                    let colour = srgb(p.colour);
                    for [a, b] in CORNERS {
                        let (u, v) = (a * ca - b * sa, a * sa + b * ca);
                        let pos = [x + right[0] * u + up[0] * v, y + right[1] * u + up[1] * v, z + right[2] * u + up[2] * v];
                        out.squares.push(SquareVertex { pos: pos.map(|c| c as f32), colour, shape: [a as f32, b as f32, leaf] });
                    }
                }
            }
        }
        if let Some(m) = mtm1.as_mut() {
            m.trucks.resize(trucks.len(), M1Truck::default());
            for (i, t) in trucks.iter().enumerate() {
                let (Some(t), Some(sound)) = (t, f.sim.sounds.get(i)) else { continue };
                let state = &mut m.trucks[i];
                let h = t.hubs;
                // The truck's level axes and its speed along them, from where its wheels are.
                let centre = [(h[0][0] + h[1][0] + h[2][0] + h[3][0]) / 4.0, 0.0, (h[0][2] + h[1][2] + h[2][2] + h[3][2]) / 4.0];
                let (mut fx, mut fz) = (h[0][0] + h[1][0] - h[2][0] - h[3][0], h[0][2] + h[1][2] - h[2][2] - h[3][2]);
                let len = fx.hypot(fz);
                let len = if len > 0.0 { len } else { 1.0 };
                fx /= len;
                fz /= len;
                let (forward, right) = ([fx, 0.0, fz], [fz, 0.0, -fx]);
                if let (Some(c), true) = (state.centre, dt > 0.0) {
                    state.speed = ((centre[0] - c[0]) * fx + (centre[2] - c[2]) * fz) / dt;
                }
                state.centre = Some(centre);
                state.timer += dt;
                let tick = state.timer >= m1::THROW_TICK_S;
                if tick {
                    state.timer %= m1::THROW_TICK_S;
                }
                for (k, tire) in sound.tires.iter().enumerate() {
                    let hub = h[k];
                    if !tire.on_ground {
                        state.last[k] = None;
                        continue;
                    }
                    let ty = tire.surface.div_euclid(100);
                    let at = [hub[0], ground(hub[0], hub[2]), hub[2]];
                    // The track: from where the tire touched last to where it touches now.
                    if let (true, Some(last)) = (m1::takes_tracks(ty), state.last[k]) {
                        for [x, z] in m1::track_texels(last[0], last[2], at[0], at[2], m1::track_width(t.radius)) {
                            m.marks.mark(x as f64, z as f64, None);
                        }
                    }
                    state.last[k] = Some(at);
                    if !tick || !m1::throws_particles(ty) || state.speed.abs() < 1.0 {
                        continue;
                    }
                    let thrown = m1::tire_throw(forward, right, t.radius * tire.spin, state.speed, &mut random);
                    let tone = art.as_ref().and_then(|a| a.texel(at[0], at[2], world_ft)).unwrap_or([120, 100, 80]);
                    for p in 0..m1::POINTS {
                        let side = (p as f64 - 1.0) * (TIRE_WIDTH / 2.0);
                        let from = [at[0] + right[0] * side, at[1] + 0.2, at[2] + right[2] * side];
                        for _ in 0..m1::PER_POINT {
                            let vel = m1::particle_velocity(thrown, &mut random);
                            m.pool.throw(from, vel, tone);
                        }
                    }
                }
            }
            let marks = &mut m.marks;
            m.pool.step(dt, ground, &mut |x, z, tone| {
                marks.mark(x, z, Some(tone));
            });
            // The points, at the copy of the world nearest the eye.
            out.points.clear();
            out.points.extend(m.pool.particles.iter().filter(|p| p.life > 0.0).map(|p| DebrisPoint {
                place: [nearest(p.pos[0], eye[0], world_ft) as f32, p.pos[1] as f32, -nearest(p.pos[2], eye[2], world_ft) as f32, 0.0],
                colour: {
                    let c = srgb(p.colour.map(|v| v as f64 / 255.0));
                    [c[0], c[1], c[2], 1.0]
                },
            }));
            out.point_px = ((view_height as f64 / 480.0).round()).max(1.0) as f32;
            // The cells given back free their layers; new and changed cells to the graphics card.
            for key in m.marks.take_dropped() {
                if let Some((layer, _)) = m.cells.remove(&key) {
                    m.free.push(layer);
                }
            }
            out.marks.clear();
            for cell in m.marks.cells.values() {
                if !m.cells.contains_key(&cell.key) {
                    let Some(layer) = m.free.pop() else { continue };
                    let n = MARK_STEPS + 1;
                    let cf = m1::CELL_FT as f64;
                    let grid: [MarkVertex; MARK_VERTICES] = std::array::from_fn(|at| {
                        let (i, j) = (at % n, at / n);
                        let x = cell.col as f64 * cf + i as f64 * cf / MARK_STEPS as f64;
                        let z = cell.row as f64 * cf + j as f64 * cf / MARK_STEPS as f64;
                        MarkVertex { pos: [x as f32, (ground(x, z) + 0.06) as f32, -z as f32], uv: [i as f32 / MARK_STEPS as f32, j as f32 / MARK_STEPS as f32], layer }
                    });
                    m.cells.insert(cell.key, (layer, grid));
                }
                let Some((layer, grid)) = m.cells.get(&cell.key) else { continue };
                if cell.dirty {
                    out.texels.push((*layer, cell.rgba.clone()));
                }
                let cf = m1::CELL_FT as f64;
                let (cx, cz) = (cell.col as f64 * cf + cf / 2.0, cell.row as f64 * cf + cf / 2.0);
                let (sx, sz) = ((nearest(cx, eye[0], world_ft) - cx) as f32, (nearest(cz, eye[2], world_ft) - cz) as f32);
                out.marks.push(grid.map(|v| MarkVertex { pos: [v.pos[0] + sx, v.pos[1], v.pos[2] - sz], ..v }));
            }
            m.marks.clean();
        }
    }
}
