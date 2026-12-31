//! `src/sim/cp4/`: Community Patch 4's physics (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 10 and 11): its rules, collision
//! shapes, truck against triangles and surface meshes, which the MTM2 step and collisions call; and the waterfall
//! build as beta 0.53 hotfix 3 does it (12, 16: `falls`, `fall_sheet`, `fall_droplets`), which the simulation never
//! reads. Its author published no source code.

// The physics modules keep the TS's comparisons as written (`!(a < b)` is not `a >= b` with NaN), its long argument
// lists and index loops, as mtm2 does.
macro_rules! ported {
    ($($m:ident),*) => {
        $(
            #[allow(
                clippy::neg_cmp_op_on_partial_ord,
                clippy::manual_range_contains,
                clippy::too_many_arguments,
                clippy::needless_range_loop,
                clippy::nonminimal_bool,
                clippy::collapsible_if,
                clippy::collapsible_else_if,
                clippy::type_complexity,
                clippy::excessive_precision,
                clippy::approx_constant
            )]
            pub mod $m;
        )*
    };
}
ported!(box_loops, coll_shape, crush_car, hit_spin, kf_shape, modern_ramp, rules, surface_mesh, truck_tri);

pub mod fall_droplets;
pub mod fall_sheet;
pub mod falls;
