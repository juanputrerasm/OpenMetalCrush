//! A drag weekend's pass coming back from the race, as OpenMTM2's race screen hands it to the weekend
//! (`src/ui/screens/race.js`, the `eventPass` branch of its end): what each truck made of the pass, by its driver in
//! the event (the drag race's `DQ_CODE`; not finished is the timeout). A Parallel pass's time counts its wall
//! penalties.

use crate::menu_race::Built;
use omc_rules::drag_event::{RERUN, TIMEOUT};
use omc_rules::drag_weekend::{DragPass, PassResult};
use omc_sim::session::RaceView;

/// Each truck of the race, in grid order, as the weekend takes it.
pub fn pass_results(view: &RaceView, built: &Built, pass: &DragPass) -> Vec<PassResult> {
    view.trucks
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let slot = built.entrants.get(i)?.slot;
            let e = pass.entrants.iter().find(|e| e.slot == slot)?;
            let clean = t.finished && t.dq.is_none() && !t.rerun;
            Some(PassResult {
                driver: e.driver,
                lane: e.slot,
                et: clean.then(|| t.race_time + t.penalty_ms / 1000.0),
                code: if t.rerun {
                    Some(RERUN)
                } else if let Some(dq) = t.dq {
                    Some(dq.code())
                } else if t.finished {
                    None
                } else {
                    Some(TIMEOUT)
                },
            })
        })
        .collect()
}
