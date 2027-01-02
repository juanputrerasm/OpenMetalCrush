# OpenPhotex (vendored)

The Rust port of [OpenPhotex](https://github.com/juanputrerasm/OpenPhotex) 1.7.10, its `rust/crates/openphotex` and
`rust/crates/openphotex-sim` sources as of OpenPhotex commit 2efe299. Apache-2.0 (LICENSE).

Do not edit these files here. Change OpenPhotex, then copy its sources again with `tools/vendor-openphotex.sh`.
The conformance tests and their fixtures stay in the OpenPhotex repository.

Pending OpenPhotex sync (base 2efe299). The candidate adds the default-off
`projectedObstacleSkin` rule in TypeScript and `projected_obstacle_skin`
in Rust. The stored-contact threshold in `postStepTruck` becomes
`ground.rules?.projectedObstacleSkin && ny >= 0 ? ny * SKIN : SKIN`.
Only OMC's resolved OMTM2 rules enable it. See the stock_wall_contact regression in omc-sim.

The Rust candidate also adds a default-off `swept_posts` flag for OMTM2.
For upright static posts narrower than the truck, the body envelope and
tires are swept separately. The post sweep is pending TypeScript parity.
See the stock_post tests for the geometry and low-speed release cases.
