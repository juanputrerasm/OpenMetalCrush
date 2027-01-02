# OpenPhotex (vendored)

The Rust port of [OpenPhotex](https://github.com/juanputrerasm/OpenPhotex) 1.7.10, its `rust/crates/openphotex` and
`rust/crates/openphotex-sim` sources as of OpenPhotex commit 2efe299. Apache-2.0 (LICENSE).

Do not edit these files here. Change OpenPhotex, then copy its sources again with `tools/vendor-openphotex.sh`.
The conformance tests and their fixtures stay in the OpenPhotex repository.

Candidate contact correction: the stored wall-contact push-out threshold in
`openphotex-sim/src/mtm2/truck/dynamics.rs` is copied from the matching
OpenPhotex TypeScript/Rust change based on 2efe299. See
`docs/OPENMTM2_BUGS.md` (slow vertical obstacle contact) for the one-expression
TypeScript counterpart and regression rationale. Refresh from OpenPhotex once
that change is accepted there.
