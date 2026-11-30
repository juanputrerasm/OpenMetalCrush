//! Which tracks a mode raced through checkpoints is played on, ported from OpenMTM2
//! `src/game/extensions/track-kinds.js`: a circuit or a rally (MTM2's and MTM1's own, CART Precision Racing's tracks,
//! listed as circuits, and 4x4 Evolution's circuits and rallies). Free roam tracks and levels, drag strips and Summit
//! Rumbles have none.

use crate::catalog::CatalogTrack;

/// The race types raced through checkpoints (`CHECKPOINT_RACE_TYPES`).
pub const CHECKPOINT_RACE_TYPES: [&str; 2] = ["circuit", "rally"];

/// Whether a catalogue track is raced through checkpoints (`hasCheckpoints`).
pub fn has_checkpoints(track: &CatalogTrack) -> bool {
    !track.free_roam_only && CHECKPOINT_RACE_TYPES.contains(&track.race_type.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::extension_by_id;
    use crate::extensions::tests::track;

    fn kinds() -> Vec<(&'static str, CatalogTrack)> {
        vec![
            ("circuit", track("A.SIT", "circuit", "MTM2", false)),
            ("rally", track("B.SIT", "rally", "MTM2", false)),
            ("cpr", track("C.SIT", "circuit", "CPR", false)),
            ("evoRally", track("D.SIT", "rally", "EVO2", false)),
            ("evoMission", track("E.SIT", "circuit", "EVO2", true)),
            ("drag", track("F.SIT", "drag", "MTM2", false)),
            ("summit", track("G.SIT", "summit", "MTM2", false)),
            ("freeroam", track("H.SIT", "freeroam", "MTM2", true)),
        ]
    }

    // tests/track-kinds.test.mjs "only circuits and rallies with checkpoints are checkpoint tracks"
    #[test]
    fn only_circuits_and_rallies_are_checkpoint_tracks() {
        let yes: Vec<&str> = kinds().into_iter().filter(|(_, t)| has_checkpoints(t)).map(|(n, _)| n).collect();
        assert_eq!(yes, ["circuit", "rally", "cpr", "evoRally"]);
    }

    // tests/track-kinds.test.mjs "Combat and Race & Rumble take the checkpoint tracks alone"
    #[test]
    fn combat_and_race_rumble_take_the_checkpoint_tracks_alone() {
        for id in ["combat", "race-rumble"] {
            let e = extension_by_id(id).unwrap();
            for (name, t) in kinds() {
                assert_eq!((e.accepts_track)(&t), has_checkpoints(&t), "{id} {name}");
            }
        }
    }
}
