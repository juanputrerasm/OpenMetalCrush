//! The anti-aliasing passes (OpenMTM2 `src/render/aa.js`; the choice and its numbers are omc-rules `aa`): MSAA is the
//! scene drawn with the hardware's samples and needs no pass. FXAA (fxaa.wgsl) and SMAA (smaa.wgsl) run over the
//! encoded picture; TAA (taa.wgsl) runs over the light values, before the glow and the curve when the lens is on, and
//! keeps nine tenths of the frame before where the new frame agrees with it. The passes run in `post`.
//!
//! Only sub-native TAAU shifts the camera by less than half a pixel for the world's draw only (`begin`): the mirror is drawn with the
//! camera as it is. The shift is a change of the projection (three.js `Camera.setViewOffset`), so the matrices the
//! resolve uses are the ones the draw was made with. OpenMetalCrush's realistic sky draws its clouds unshifted
//! (real_sky.rs), so where they are in the sky the resolve takes the frame before from the pixel's own place, which
//! this frame's shift (`TaaFrame::shift`) leads back to (taa.wgsl `before`): from the shifted sample's place the
//! clouds' steady picture would move with the shift.

use glam::{Mat4, Quat, Vec3};
use omc_rules::aa::{aa_resets, taau_jitter, TAA_HISTORY};

/// TAA's state from frame to frame (`createAntiAlias`'s `frame`, `haveHistory`, `slot`, the matrices kept).
#[derive(Debug, Clone, Default)]
pub struct Taa {
    frame: u32,
    /// The steady picture the next frame reads: 0 or 1.
    pub slot: usize,
    have_history: bool,
    prev_pos: Vec3,
    prev_turn: Quat,
    prev_view_proj: Mat4,
    prev_view: Mat4,
}

/// What TAA's pass needs this frame (`settle`'s uniforms).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TaaFrame {
    pub inv_proj: Mat4,
    pub cam_world: Mat4,
    pub prev_view_proj: Mat4,
    pub prev_view: Mat4,
    /// How much of the frame before is kept: 0 after a cut, else `TAA_HISTORY`.
    pub keep: f32,
    /// This frame's shift, of the picture's width and height: what the camera's own projection puts at a pixel's
    /// centre, the shifted one draws this far right and down of it.
    pub shift: [f32; 2],
}

impl Taa {
    /// Drop the kept frame (a new race, a new size: `setSize`).
    pub fn reset(&mut self) {
        self.have_history = false;
    }

    /// Native temporal filtering uses fixed pixel centres and a separate SMAA pass.
    pub fn native_projection(&self, proj: Mat4) -> Mat4 {
        proj
    }

    /// TAAU jitter: cycles a scale-aware Halton phase sequence so upscaling resolves uniform subpixel coverage.
    pub fn jitter_taau(&mut self, proj: Mat4, size: [u32; 2], scale: f64) -> Mat4 {
        // At 1:1 the resolve already has a sample at every output centre.
        // Moving the grid here makes thin edges pulse when history is rejected.
        if scale >= 1.0 {
            return proj;
        }
        self.frame += 1;
        let [jx, jy] = taau_jitter(self.frame, scale);
        let mut p = proj;
        p.z_axis.x -= 2.0 * jx as f32 / size[0].max(1) as f32;
        p.z_axis.y += 2.0 * jy as f32 / size[1].max(1) as f32;
        p
    }

    /// The resolve's matrices for this frame (`settle`), `jittered` the projection the world was drawn with, `view` and
    /// `proj` the camera's own; a cut (the camera moved more than `TAA_RESET_FT` or turned more than `TAA_RESET_TURN`)
    /// drops the kept frame. Flips the steady pictures for the next frame.
    pub fn settle(&mut self, jittered: Mat4, view: Mat4, proj: Mat4) -> TaaFrame {
        let cam_world = view.inverse();
        let (_, turn, pos) = cam_world.to_scale_rotation_translation();
        let reset = !self.have_history || aa_resets(pos.distance(self.prev_pos) as f64, turn.angle_between(self.prev_turn) as f64);
        let out = TaaFrame {
            inv_proj: jittered.inverse(),
            cam_world,
            prev_view_proj: self.prev_view_proj,
            prev_view: self.prev_view,
            keep: if reset { 0.0 } else { TAA_HISTORY as f32 },
            shift: [(proj.z_axis.x - jittered.z_axis.x) / 2.0, (jittered.z_axis.y - proj.z_axis.y) / 2.0],
        };
        self.prev_pos = pos;
        self.prev_turn = turn;
        self.prev_view_proj = proj * view;
        self.prev_view = view;
        self.have_history = true;
        self.slot = 1 - self.slot;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_history_advances_without_moving_the_camera() {
        let mut t = Taa::default();
        let proj = crate::renderer::perspective_rh(1.0, 1.5, 0.5, 1000.0);
        for i in 0..128 {
            let draw = t.native_projection(proj);
            let f = t.settle(draw, Mat4::IDENTITY, proj);
            assert_eq!(draw, proj);
            assert_eq!(f.shift, [0.0; 2]);
            assert_eq!(f.keep > 0.0, i > 0);
        }
    }

    #[test]
    fn native_size_taau_has_no_shift_and_keeps_temporal_history() {
        let mut t = Taa::default();
        let proj = crate::renderer::perspective_rh(1.0, 1.5, 0.5, 1000.0);
        for i in 0..32 {
            let drawn = t.jitter_taau(proj, [2560, 1440], 1.0);
            assert_eq!(drawn, proj);
            let f = t.settle(drawn, Mat4::IDENTITY, proj);
            assert_eq!(f.shift, [0.0; 2]);
            assert_eq!(f.keep, if i == 0 { 0.0 } else { TAA_HISTORY as f32 });
        }
    }

    #[test]
    fn the_shift_stays_within_half_a_pixel_and_a_cut_drops_the_kept_frame() {
        let mut t = Taa::default();
        let proj = crate::renderer::perspective_rh(1.0, 1.5, 0.5, 1000.0);
        let look = |eye: Vec3, at: Vec3| crate::renderer::look_to_rh(eye, at - eye, Vec3::Y);
        for _ in 0..16 {
            let j = t.jitter_taau(proj, [1920, 1080], 0.75);
            assert!((j.z_axis.x - proj.z_axis.x).abs() * 1920.0 / 2.0 <= 0.5 + 1e-4);
            assert!((j.z_axis.y - proj.z_axis.y).abs() * 1080.0 / 2.0 <= 0.5 + 1e-4);
        }
        let view = look(Vec3::new(0.0, 5.0, 0.0), Vec3::new(0.0, 5.0, -10.0));
        assert_eq!(t.settle(proj, view, proj).keep, 0.0, "the first frame keeps nothing");
        assert_eq!(t.settle(proj, view, proj).keep, 0.9);
        let moved = look(Vec3::new(41.0, 5.0, 0.0), Vec3::new(41.0, 5.0, -10.0));
        assert_eq!(t.settle(proj, moved, proj).keep, 0.0, "a cut");
        let turned = look(Vec3::new(41.0, 5.0, 0.0), Vec3::new(51.0, 5.0, -10.0));
        assert_eq!(t.settle(proj, turned, proj).keep, 0.0, "turned 45 degrees");
    }

    #[test]
    fn the_shift_leads_from_a_pixels_centre_to_its_own_place() {
        let mut t = Taa::default();
        let proj = crate::renderer::perspective_rh(1.0, 1.5, 0.5, 1000.0);
        let view = crate::renderer::look_to_rh(Vec3::new(0.0, 5.0, 0.0), Vec3::NEG_Z, Vec3::Y);
        let uv = glam::Vec2::new(0.3, 0.6);
        let mut shifted = false;
        for _ in 0..8 {
            let jittered = t.jitter_taau(proj, [1920, 1080], 0.75);
            let f = t.settle(jittered, view, proj);
            assert!(f.shift[0].abs() <= 0.5 / 1920.0 + 1e-7 && f.shift[1].abs() <= 0.5 / 1080.0 + 1e-7);
            // What the shifted projection draws `shift` from the centre, the camera's own puts at the centre.
            let at = uv + glam::Vec2::from(f.shift);
            let p = f.inv_proj * glam::Vec4::new(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.7, 1.0);
            let c = proj * (p / p.w);
            let back = glam::Vec2::new(c.x / c.w * 0.5 + 0.5, 0.5 - c.y / c.w * 0.5);
            assert!((back - uv).abs().max_element() < 1e-5, "{back} against {uv}");
            shifted |= f.shift != [0.0; 2];
        }
        assert!(shifted);
    }
}
