//! An Evolution truck's lamps (foreign-truck-build.js `evoLights`): the TRK's lights in MTM2's shape, with their lens
//! and cone art, and its body's lens groups (LIGHTHL and the rest) paired with them for their glow
//! (game/truck-lights.js `evoLampLights`). Built without them, an Evolution truck showed no lamp at all, by night or
//! with the Headlights key. Skips when 4x4 Evolution 2's TRUCK.POD is absent.

mod common;

use omc_assets::foreign_truck::build_foreign_truck_render;
use omc_assets::install::mount_file_as;
use omc_assets::pod_set::PodSet;
use omc_assets::render_data::lamp_texture_key;
use omc_rules::truck_lights::{evo_lamp_group, evo_lamp_lights, Lamp};

#[test]
fn an_evolution_truck_has_its_lamps() {
    let Some(path) = omc_assets::install::find_case_insensitive(&common::games().join("evo2"), "TRUCK.POD") else {
        eprintln!("skipped: no 4x4 Evolution 2 install");
        return;
    };
    let vfs = PodSet::new(vec![mount_file_as(&path, "TRUCK.POD", "EVO2").unwrap()]);
    let built = build_foreign_truck_render(&vfs, "EVO2:JGCRSUV.TRK").expect("built");
    let lights = &built.render.lights;
    assert!(lights.iter().any(|l| l.kind == 0), "no headlight: {lights:?}");
    assert!(lights.iter().any(|l| l.kind == 1), "no brake lamp: {lights:?}");
    // Each lamp's art is in the truck's textures under its lamp key.
    for l in lights.iter().filter(|l| !l.source.is_empty()) {
        assert!(built.textures.iter().any(|t| t.name == lamp_texture_key(&l.source)), "{}", l.source);
    }
    // Its body's lens groups pair with those lights.
    let lamps: Vec<Lamp> = lights.iter().map(|l| Lamp { kind: l.kind, pos: l.pos, heading: l.heading, ..Default::default() }).collect();
    let paired = evo_lamp_lights(&lamps);
    let body = built.render.parts.iter().find(|p| p.role == "body").expect("body");
    let groups: Vec<&str> = body.model.meshes.iter().filter_map(|m| evo_lamp_group(&m.group_name)).collect();
    assert!(groups.iter().any(|g| paired.iter().any(|(p, _)| p == g)), "groups {groups:?}, paired {paired:?}");
}
