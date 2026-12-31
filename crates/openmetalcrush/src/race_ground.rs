//! The ground a race is drawn on with "Smooth terrain" (OpenMTM2 race.js and replay.js: `relief`, `seat`, `seated`;
//! render/scenery.js `groundAt`): the drawn ground (omc-rules `terrain_relief`) made once as the race starts from the
//! build's relief data, read off its fine mesh where one is drawn (omc-rules `drawn_ground`), and each drawn truck seated
//! on it wheel by wheel (`conform_pose`). The simulation's trucks stay on the game's own ground.

use omc_assets::render_data::{RenderData, TruckRender};
use omc_assets::sim_data::TrackSim;
use omc_render::TruckPose;
use omc_rules::drawn_ground::DrawnGround;
use omc_rules::terrain_relief::{conform_pose, create_relief, tire_radius_ft, Relief, ReliefHeights, SeatAxle, SeatGround, SeatPose};

/// The drawn ground of a race.
pub struct RaceGround {
    relief: Relief,
    /// Smooth terrain: the drawn trucks are seated on the drawn ground (without it the relief is the game's own and the
    /// mesh is cut only for the snow).
    smoothed: bool,
    drawn: Option<DrawnGround>,
    water_level_ft: Option<f64>,
}

impl RaceGround {
    /// The drawn ground the build was made with (race.js: `build.relief ? createRelief(...) : null`, scenery.js `drawn`
    /// off the mesh); None when the ground drawn is the game's own two triangles a cell with no snow on them.
    pub fn from_build(render: &RenderData, sim: &TrackSim) -> Option<RaceGround> {
        let data = render.relief.as_ref();
        if data.is_none() && render.terrain.relief.is_none() {
            return None;
        }
        let heights = match (&sim.heights, &sim.heights_ft) {
            (Some(h), _) => ReliefHeights::Steps(h),
            (None, Some(ft)) => ReliefHeights::Feet(ft),
            _ => return None,
        };
        let relief = create_relief(heights, data);
        // The ground as it is drawn, read off its mesh (scenery.js `drawn`).
        let drawn = render.terrain.relief.as_ref().and_then(|l| DrawnGround::new(&l.fine.mesh.positions, &l.fine.mesh.indices, &l.fine.snow));
        Some(RaceGround { relief, smoothed: data.is_some(), drawn, water_level_ft: sim.water_level_ft })
    }

    /// The drawn ground's height at game (x, z), feet, without snow: its mesh's where it has one, else the surface the
    /// mesh was cut from (scenery.js `groundAt`).
    pub fn ground_at(&self, x: f64, z: f64) -> f64 {
        self.drawn.as_ref().and_then(|d| d.height_at(x, z)).unwrap_or_else(|| self.relief.height_at(x, z))
    }

    /// The height of what is drawn at game (x, z), feet: the drawn ground and the settled snow that is `down` (0 to 1,
    /// the ground's clock) on it, as the mesh has it (scenery.js `surfaceAt`). What follows the ground follows this.
    pub fn surface_at(&self, x: f64, z: f64, down: f64) -> f64 {
        let ground = self.ground_at(x, z);
        match &self.drawn {
            Some(d) if d.has_snow() && down > 0.0 => ground + d.snow_at(x, z) * down,
            _ => ground,
        }
    }

    /// How deep the settled snow lies at game (x, z), feet, where the drawn mesh carries it (a race begun in Snow with
    /// Smooth terrain and Snow cover: scenery.js `drawn.snowAt`), or none.
    pub fn settled_snow_at(&self, x: f64, z: f64) -> Option<f64> {
        self.drawn.as_ref().filter(|d| d.has_snow()).map(|d| d.snow_at(x, z))
    }

    /// For tests: level ground at height 0 whose first cell (game x and z 0 to 32 ft) is drawn with snow settling
    /// `snow_ft` deep on it.
    #[cfg(test)]
    pub fn snowy_cell(snow_ft: f32) -> RaceGround {
        use omc_rules::terrain_relief::{CELL_FT, GRID};
        let c = CELL_FT as f32;
        let positions = [0.0, 0.0, 0.0, c, 0.0, 0.0, 0.0, 0.0, -c, c, 0.0, -c];
        let drawn = DrawnGround::new(&positions, &[0, 1, 2, 1, 3, 2], &[snow_ft; 4]);
        RaceGround { relief: create_relief(ReliefHeights::Feet(&vec![0.0; GRID * GRID]), None), smoothed: false, drawn, water_level_ft: None }
    }

    /// In Snow the water is ice, level over its bed (race.js `weatherScene.weather === 5 ? build.waterLevelFt`): a wheel
    /// over it is left alone.
    pub fn ice_level_ft(&self, weather: i32) -> Option<f64> {
        if omc_rules::weather::plain_weather(weather) == 5 {
            self.water_level_ft
        } else {
            None
        }
    }
}

/// Seated on the ground as its mesh is drawn, against the game's own ground under the wheel (race.js `seat`).
impl SeatGround for RaceGround {
    fn sim_at(&self, x: f64, z: f64) -> f64 {
        self.relief.sim_at(x, z)
    }
    fn sim_slope_at(&self, x: f64, z: f64) -> f64 {
        self.relief.sim_slope_at(x, z)
    }
    fn offset_at(&self, x: f64, z: f64) -> f64 {
        self.ground_at(x, z) - self.relief.sim_at(x, z)
    }
}

/// A truck model's wheels for seating (race.js `seats`): its hubs (the TRK's anchors, FR FL RR RL) and its tire's radius;
/// its own tire's size (radius, width, feet) where it has one (a 4x4 Evolution or CART vehicle: the build's `tire`), for
/// how much it throws and how wide its tracks are (race.js `wheels: wheelShare(model.tire)`, `tread: treadShare`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Seat {
    pub hubs: [Option<[f64; 3]>; 4],
    pub radius: f64,
    pub tire: Option<(f64, f64)>,
    /// The size its truck is drawn at against its own (`scaled`).
    pub scale: f64,
}

impl Seat {
    /// The seat of a truck at `s` times its size (Tiny trucks; race.js `seats`): an MTM truck's own tire is 3 by 4 ft.
    pub fn scaled(self, s: f64) -> Seat {
        if s == 1.0 {
            return self;
        }
        let (r, w) = self.tire.unwrap_or((3.0, 4.0));
        Seat { hubs: self.hubs.map(|h| h.map(|h| h.map(|v| v * s))), radius: self.radius * s, tire: Some((r * s, w * s)), scale: s }
    }
    /// How much it throws against a stock truck (game/tire-effects.js `wheelShare`).
    pub fn wheels(&self) -> f64 {
        omc_rules::tire_effects::wheel_share(self.tire)
    }
    /// How wide its tracks are against a stock truck's (game/tire-effects.js `treadShare`).
    pub fn tread(&self) -> f64 {
        omc_rules::tire_effects::tread_share(self.tire.map(|t| t.1))
    }
}

/// Each built truck's seat, by `RenderData::trucks`, with its tire's size from the build's simulation figures.
pub fn seats(render: &RenderData, sim: &omc_assets::sim_data::TrackSim) -> Vec<Seat> {
    render.trucks.iter().map(|t| Seat { tire: sim.truck(&t.file).and_then(|s| s.tire).map(|t| (t.radius_ft, t.width_ft)), ..seat_of(t) }).collect()
}

fn seat_of(t: &TruckRender) -> Seat {
    let tire = t.parts.iter().find(|p| p.role == "tireRight").or_else(|| t.parts.iter().find(|p| p.role == "tireLeft"));
    let radius = tire_radius_ft(tire.and_then(|p| p.model.bounds).map(|b| (b.min[1], b.max[1])));
    Seat { hubs: std::array::from_fn(|i| t.anchors.get(i).copied().flatten()), radius, tire: None, scale: 1.0 }
}

/// A drawn truck's pose seated on the drawn ground (`conformPose`); `ice_level_ft` in Snow the water's level.
pub fn seated(pose: &TruckPose, ground: &RaceGround, seat: &Seat, ice_level_ft: Option<f64>) -> TruckPose {
    // Without Smooth terrain the trucks stand on the ground drawn (race.js: `seat` only with `relief`).
    if !ground.smoothed {
        return *pose;
    }
    let given = SeatPose {
        pos: pose.pos,
        matrix: pose.matrix,
        axles: pose.axles.map(|(articulation, travel)| SeatAxle { articulation, travel }),
        seat_lift: 0.0,
    };
    let moved = conform_pose(&given, ground, &seat.hubs, seat.radius, ice_level_ft);
    TruckPose { pos: moved.pos, axles: moved.axles.map(|a| (a.articulation, a.travel)), ..*pose }
}

/// Read-only bridge candidates for the Advanced camera. No physics state is changed.
pub struct CameraDecks {
    grid: Option<omc_rules::ground_boxes::CoverTest>,
    slabs: Vec<DeckSlab>,
    width: f64,
}

struct DeckSlab {
    center: [f64; 3],
    half: [f64; 3],
    m: [f64; 9],
}

impl CameraDecks {
    pub fn new(grid: Option<omc_rules::ground_boxes::CoverTest>, boxes: &[openphotex_sim::mtm2::SimBox], evo: &[openphotex_sim::mtm2::SimBox], width: f64) -> Self {
        // Thin, broad collision boxes can be bridge segments on older tracks.
        // Exclude loose props, walls, decorative boxes and mesh bounding boxes.
        let slabs = boxes.iter().chain(evo).filter(|b| {
            b.mass == 0.0 && b.shape.is_none() && !matches!(b.box_type, 6..=9)
                && b.half[0].min(b.half[2]) >= 6.0 && b.half[1] <= 4.0
                && b.matrix[4] > 0.85 && b.vel == [0.0; 3]
        }).map(|b| DeckSlab { center: b.pos, half: b.half, m: b.matrix }).collect();
        Self { grid, slabs, width }
    }

    pub fn below(&self, x: f64, z: f64, ceiling: f64, mesh: Option<&omc_sim::mesh_ground::MeshGround>) -> Option<f64> {
        let mut best = self.grid.as_ref().and_then(|g| g.deck_below(x, z, ceiling)).unwrap_or(f64::NEG_INFINITY);
        if let Some(m) = mesh {
            if let Some(y) = m.surface_below(x, ceiling, z, 256.0, None, |_, _| f64::NEG_INFINITY) {
                best = best.max(y);
            }
        }
        let wrap = |v: f64| if self.width > 0.0 { v - (v / self.width).round() * self.width } else { v };
        for b in &self.slabs {
            let dx = wrap(x - b.center[0]);
            let dz = wrap(z - b.center[2]);
            let m = b.m;
            // Intersect a vertical line with the oriented top face in local coordinates.
            let dy = (b.half[1] - m[1]*dx - m[7]*dz) / m[4];
            let top = b.center[1] + dy;
            if top > best && top <= ceiling
                && (m[0]*dx + m[3]*dy + m[6]*dz).abs() <= b.half[0]
                && (m[2]*dx + m[5]*dy + m[8]*dz).abs() <= b.half[2] {
                best = top;
            }
        }
        best.is_finite().then_some(best)
    }
}

#[cfg(test)]
mod deck_tests {
    use super::CameraDecks;
    use openphotex_sim::mtm2::create_box;

    #[test]
    fn evo_crossing_respects_both_road_levels_and_ignores_rails() {
        let slab = |pos, size| create_box(&pos, &size, 0.0, &[0.0; 3]);
        let scenery = [
            slab([120.0, 98.0, 120.0], [42.0, 4.0, 200.0]),
            slab([120.0, 62.0, 120.0], [240.0, 4.0, 42.0]),
            slab([140.0, 102.0, 120.0], [2.0, 4.0, 200.0]),
        ];
        let decks = CameraDecks::new(None, &[], &scenery, 8192.0);
        assert_eq!(decks.below(120.0, 120.0, 105.0, None), Some(100.0));
        assert_eq!(decks.below(140.0, 120.0, 105.0, None), Some(100.0));
        assert_eq!(decks.below(120.0, 120.0, 69.0, None), Some(64.0));
        assert_eq!(decks.below(120.0, 120.0, 50.0, None), None);
        assert_eq!(decks.below(120.0, 221.0, 105.0, None), None);
    }
}
