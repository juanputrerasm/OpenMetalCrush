//! Collisions: boxes, ground boxes, ramps, edges, top-crush cars, wall faces, truck pairs (`src/sim/mtm2/collide/`).

pub mod r#box;
pub mod box_box;
pub mod box_step;
pub mod edges;
pub mod faces;
pub mod moving_object;
mod post;
pub mod ramp;
pub mod top_crush;
pub mod truck_box;
pub mod truck_face;
pub mod truck_pair;
pub mod truck_truck;
