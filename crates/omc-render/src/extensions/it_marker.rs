//! An extension's arrow over one truck, ported from OpenMTM2 `src/render/extensions/it-marker.js` (docs/EXTENSIONS.md):
//! Tag's It, Cops and Robbers' robber, the chase's suspect. A flat arrow above the truck, turned to face the camera,
//! drawn in the world over everything else so it can be found from anywhere on the track. Far away it keeps a least
//! size on the screen, and past the camera's far plane it is drawn along the same line of sight just inside it. The
//! outline is game/extensions/tag.js `IT_ARROW` (omc-rules `extensions::tag`), tip down, in the marker's own XY plane;
//! copying the camera's turn puts that plane's +Z toward the camera and its down toward the bottom of the picture.

use super::gpu::MarkerVertex;
use super::srgb;
use glam::Vec3;
use omc_rules::extensions::tag::IT_ARROW;

/// Feet above the truck's origin where the arrow's centre hangs (`ABOVE_FT`).
pub const ABOVE_FT: f64 = 15.0;
/// The arrow's height in feet, and the least share of the picture's height it keeps far away.
pub const ARROW_FT: f64 = 6.45;
pub const MIN_SCREEN: f64 = 0.035;
/// Past this share of the far plane the arrow is drawn nearer, on the same line of sight.
pub const FAR_SHARE: f64 = 0.9;
/// The dark rim drawn first (`edge`), 14 percent larger, a hundredth of a foot behind.
const EDGE: u32 = 0x1a1008;
const EDGE_SCALE: f32 = 1.14;

/// The camera the frame is drawn with: its place (scene feet), its axes (scene), its vertical field of view and far
/// plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkerCamera {
    pub position: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
    pub fov_deg: f64,
    pub far: f64,
}

impl MarkerCamera {
    /// From the game's frame (feet; the scene's z mirrored).
    pub fn from_game(position: [f64; 3], forward: [f64; 3], up: [f64; 3], fov_deg: f64, far: f64) -> MarkerCamera {
        let s = |v: [f64; 3]| Vec3::new(v[0] as f32, v[1] as f32, -v[2] as f32);
        MarkerCamera { position: s(position), forward: s(forward), up: s(up), fov_deg, far }
    }
}

/// Where the arrow is this frame: its centre (scene feet) and its scale (`update`'s `group.position`, `group.scale`).
pub fn placement(pos: [f64; 3], camera: &MarkerCamera, time: f64) -> (Vec3, f64) {
    let bob = (time * 2.4).sin() * 0.55;
    // Game feet to the scene: z is mirrored, the same as the trucks.
    let mut at = Vec3::new(pos[0] as f32, (pos[1] + ABOVE_FT + bob) as f32, -pos[2] as f32);
    let mut distance = at.distance(camera.position) as f64;
    let mut scale = 1.0;
    let limit = camera.far * FAR_SHARE;
    if distance > limit && distance > 0.0 {
        // Beyond the far plane: the same direction, nearer, and as big on the screen as it would be there.
        at = (at - camera.position) * (limit / distance) as f32 + camera.position;
        scale = limit / distance;
        distance = limit;
    }
    let tan_half = (camera.fov_deg.to_radians() / 2.0).tan();
    let least = (MIN_SCREEN * 2.0 * distance * tan_half) / ARROW_FT;
    (at, scale.max(least))
}

/// The arrow's triangles for the frame (`update`): its rim, then its face in `colour` (`#rrggbb`), turned as the
/// camera is; none for no truck.
pub fn marker_vertices(pos: Option<[f64; 3]>, camera: &MarkerCamera, time: f64, colour: [u8; 3]) -> Vec<MarkerVertex> {
    let Some(pos) = pos else { return Vec::new() };
    let (at, scale) = placement(pos, camera, time);
    let back = -camera.forward.normalize_or(Vec3::NEG_Z);
    let right = camera.forward.cross(camera.up).normalize_or(Vec3::X);
    let up = back.cross(right);
    let s = scale as f32;
    let mut out = Vec::with_capacity(IT_ARROW.len() * 6);
    let edge = [(EDGE >> 16) as u8, (EDGE >> 8) as u8, EDGE as u8];
    for (rgb, k, z) in [(edge, EDGE_SCALE, -0.01f32), (colour, 1.0, 0.0)] {
        let c = srgb(rgb, 1.0);
        let p = |q: [f64; 2]| MarkerVertex { pos: (at + (right * q[0] as f32 * k + up * q[1] as f32 * k + back * z) * s).to_array(), colour: c };
        // The outline is seen whole from its tip: a fan from it (three.js `ShapeGeometry`'s triangles cover the same).
        for i in 1..IT_ARROW.len() - 1 {
            out.extend([p(IT_ARROW[0]), p(IT_ARROW[i]), p(IT_ARROW[i + 1])]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> MarkerCamera {
        MarkerCamera { position: Vec3::new(0.0, 10.0, 0.0), forward: Vec3::new(0.0, 0.0, -1.0), up: Vec3::Y, fov_deg: 60.0, far: 2000.0 }
    }

    // tests/extensions.test.mjs "the It marker is an arrow pointing down, wound so its +Z face is the front"
    #[test]
    fn the_it_marker_is_an_arrow_pointing_down() {
        let tip = IT_ARROW[0];
        assert!(IT_ARROW.iter().all(|p| p[1] >= tip[1]));
        assert_eq!(IT_ARROW.iter().filter(|p| p[1] == tip[1]).count(), 1);
        assert!(IT_ARROW.iter().any(|p| p[0] < -2.0) && IT_ARROW.iter().any(|p| p[0] > 2.0), "the head is wider than the shaft");
        assert!(IT_ARROW.iter().any(|p| p[0].abs() < 1.0 && p[1] > 2.0), "the shaft rises above the head");
        // Counter-clockwise seen from +Z: a positive area.
        let area: f64 = (0..IT_ARROW.len()).map(|i| {
            let (a, b) = (IT_ARROW[i], IT_ARROW[(i + 1) % IT_ARROW.len()]);
            a[0] * b[1] - b[0] * a[1]
        }).sum::<f64>() / 2.0;
        assert!(area > 0.0, "area {area}");
    }

    #[test]
    fn the_arrow_hangs_over_the_truck_and_faces_the_camera() {
        let c = camera();
        let v = marker_vertices(Some([0.0, 0.0, 100.0]), &c, 0.0, [0xff, 0xa2, 0x1f]);
        assert_eq!(v.len(), 2 * (IT_ARROW.len() - 2) * 3);
        // Its tip below its middle, its face square to the camera (all of it at one depth along the view).
        let face = &v[v.len() / 2..];
        let depth: Vec<f32> = face.iter().map(|p| Vec3::from(p.pos).dot(c.forward)).collect();
        assert!(depth.iter().all(|d| (d - depth[0]).abs() < 1e-3));
        let tip = face[0].pos;
        assert!((tip[1] - (15.0 - 3.4)).abs() < 1e-3 && tip[2] == -100.0, "{tip:?}");
        // The rim drawn first, larger.
        assert!(v[0].pos[1] < tip[1]);
        assert!(marker_vertices(None, &c, 0.0, [255, 0, 0]).is_empty());
    }

    #[test]
    fn far_away_it_keeps_its_size_on_the_screen_and_stays_inside_the_far_plane() {
        let c = camera();
        let (at, scale) = placement([0.0, 0.0, 5000.0], &c, 0.0);
        let d = at.distance(c.position) as f64;
        assert!((d - 1800.0).abs() < 1.0, "{d}");
        let least = MIN_SCREEN * 2.0 * 1800.0 * (30f64.to_radians().tan()) / ARROW_FT;
        assert!((scale - least).abs() < 1e-6);
        let (_, near) = placement([0.0, 0.0, 30.0], &c, 0.0);
        assert_eq!(near, 1.0);
    }
}
