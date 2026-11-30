//! Freestyle's entry of the race adapter, ported from OpenMTM2 `src/game/extensions/race-loader.js` (`FREESTYLE`): the
//! run's payload (its minutes, Trick physics and the judging weights), the time it used for the Winner's Circle, the
//! HUD's board, the moments announced with the crowd's YeeHaw, and the results' breakdown. Kept apart from
//! `race_loader` so each mode's entry is its own file; `race_loader` calls these.

use super::freestyle::{moment_text, Moment};
use super::race_loader::{ExtensionRace, ExtensionResult, HudMemory, HudRace, HudSound, HudView, PrepareCtx, Tr};
use super::Manifest;
use crate::race_setup::format_race_time;
use serde_json::{json, Value};

/// The score as shown: one decimal (`scoreOf`).
fn score_of(x: Option<f64>) -> String {
    format!("{:.1}", x.filter(|v| v.is_finite()).unwrap_or(0.0))
}

/// `FREESTYLE.prepare`: Trick physics is on unless the player turned it off (freestyle.js `freestyleRules`).
pub fn prepare(e: &Manifest, ctx: &PrepareCtx<'_>) -> ExtensionRace {
    let s = ctx.settings;
    let mut simulation = json!({
        "mode": e.id,
        "minutes": ctx.length,
        "trickPhysics": s.get("trickPhysics") != Some(&Value::Bool(false)),
        "airPitchControl": s.get("airPitchControl").cloned().unwrap_or(Value::Null),
        "airRotationDamping": s.get("airRotationDamping").cloned().unwrap_or(Value::Null),
        "groundYawDamping": s.get("groundYawDamping").cloned().unwrap_or(Value::Null),
    });
    let o = simulation.as_object_mut().expect("an object");
    for (k, v) in s.iter().filter(|(k, _)| k.starts_with("weight_")) {
        o.insert(k.clone(), v.clone());
    }
    ExtensionRace { id: e.id, dress: json!({ "mode": e.id }), simulation }
}

/// `FREESTYLE.resultTime`: the time the run used, all of it, or less when it was left early.
pub fn result_time(length: u32, state: Option<&Value>) -> f64 {
    let whole = length as f64 * 60.0;
    match state.and_then(|s| s.get("left")).and_then(Value::as_f64).filter(|l| l.is_finite()) {
        Some(left) => (whole - left).max(0.0),
        None => whole,
    }
}

fn categories(state: &Value) -> Vec<(String, f64, f64)> {
    state
        .get("categories")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|c| (c.get("label").and_then(Value::as_str).unwrap_or("").to_string(), c.get("score").and_then(Value::as_f64).unwrap_or(0.0), c.get("weight").and_then(Value::as_f64).unwrap_or(0.0)))
                .collect()
        })
        .unwrap_or_default()
}

fn deduction(state: &Value, key: &str) -> f64 {
    state.get("deductions").and_then(|d| d.get(key)).and_then(Value::as_f64).unwrap_or(0.0)
}

/// `FREESTYLE.hud`: the clock, the score and the categories, the deductions, and each moment judged since the last
/// frame announced (a spectacular one with the crowd's YeeHaw).
pub fn hud(state: &Value, race: &HudRace, t: Tr<'_>, previous: &HudMemory) -> HudView {
    let (mut flashes, mut sounds) = (Vec::new(), Vec::new());
    let mut phase = previous.phase;
    let left = state.get("left").and_then(Value::as_f64).unwrap_or(0.0);
    let mut rows = vec![vec![t("Time Remaining:", &[]), format_race_time(left)], vec![t("Score:", &[]), score_of(state.get("score").and_then(Value::as_f64))], vec![String::new(), String::new()]];
    for (label, score, weight) in categories(state) {
        rows.push(vec![t(&label, &[]), format!("{} / {}", score_of(Some(score)), score_of(Some(weight)))]);
    }
    let (reverse, crashes) = (deduction(state, "reverse"), deduction(state, "crashes"));
    if reverse > 0.0 {
        rows.push(vec![t("Reversing", &[]), format!("-{}", score_of(Some(reverse)))]);
    }
    if crashes > 0.0 {
        rows.push(vec![t("Crashes", &[]), format!("-{}", score_of(Some(crashes)))]);
    }
    let moments: Vec<Moment> = state.get("moments").and_then(Value::as_array).map(|a| a.iter().filter_map(Moment::from_json).collect()).unwrap_or_default();
    let events = state.get("events").and_then(Value::as_f64).unwrap_or(0.0) as i64;
    // The JS's `previous.events ?? state.events`: the first frame announces nothing it did not see happen.
    let before = if previous.phase.is_none() && previous.events == 0 { events } else { previous.events };
    let fresh = (events - before).clamp(0, moments.len() as i64) as usize;
    for m in &moments[moments.len() - fresh..] {
        if let Some(text) = moment_text(t, m) {
            flashes.push(text);
        }
        if ["hugeAir", "backFlip", "frontFlip", "roll", "bigSave", "combo"].contains(&m.kind) {
            sounds.push(HudSound { kind: "yeehaw", truck: 0 });
        }
    }
    if phase.is_none() && race.started {
        flashes.push(t("Freestyle! Use all your time: big air, wheelies, donuts and saves.", &[]));
        phase = Some("started");
    }
    if left <= 10.0 && left > 0.0 && phase == Some("started") {
        flashes.push(t("10 seconds left!", &[]));
        phase = Some("ending");
    }
    HudView { rows: Some(rows), flashes, sounds, memory: HudMemory { events, phase } }
}

/// `FREESTYLE.result`: the score to one decimal and the breakdown, for the player.
pub fn result(state: &Value, index: usize, t: Tr<'_>) -> Option<ExtensionResult> {
    if index != 0 {
        return None;
    }
    let mut detail: Vec<String> = categories(state).into_iter().map(|(label, score, weight)| format!("{}: {} / {}", t(&label, &[]), score_of(Some(score)), score_of(Some(weight)))).collect();
    let (reverse, crashes) = (deduction(state, "reverse"), deduction(state, "crashes"));
    if reverse > 0.0 {
        detail.push(format!("{}: -{}", t("Reversing", &[]), score_of(Some(reverse))));
    }
    if crashes > 0.0 {
        detail.push(format!("{}: -{}", t("Crashes", &[]), score_of(Some(crashes))));
    }
    Some(ExtensionResult { score_text: Some(score_of(state.get("score").and_then(Value::as_f64))), detail })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::freestyle::{category_json, create_freestyle, freestyle_score, freestyle_step, Sample};
    use crate::extensions::race_loader::{extension_hud, extension_result, extension_result_time};

    fn tr(tag: &str, args: &[&str]) -> String {
        crate::strings::fill(tag, args)
    }

    // tests/freestyle.test.mjs "freestyle: the HUD shows the clock, the score and the categories, and announces new
    // moments"
    #[test]
    fn the_hud_shows_the_clock_the_score_and_the_categories() {
        let mut g = create_freestyle(120.0);
        let air = Sample { pos: [0.0; 3], up: 1.0, forward_y: 0.0, right_y: 0.0, speed: 40.0, forward: 40.0, rates: [0.0; 3], wheels: [false; 4], reverse: false, heli: false, hit: None };
        for _ in 0..60 {
            freestyle_step(&mut g, 1.0 / 60.0, &air);
        }
        freestyle_step(&mut g, 1.0 / 60.0, &Sample { wheels: [true; 4], ..air });
        let score = freestyle_score(&g, None);
        let state = json!({
            "mode": "freestyle", "left": 100.0, "done": false, "score": score.total,
            "categories": score.categories.iter().map(category_json).collect::<Vec<_>>(),
            "deductions": { "reverse": score.reverse, "crashes": score.crashes },
            "moments": g.moments.iter().map(|m| m.to_json()).collect::<Vec<_>>(), "events": g.events,
        });
        let race = HudRace { started: true, ..Default::default() };
        let view = extension_hud(Some(&state), &race, &["Me".into()], &tr, 0, &HudMemory { events: 0, phase: Some("started") }).unwrap();
        let rows = view.rows.unwrap();
        assert_eq!(rows[0], vec!["Time Remaining:".to_string(), format_race_time(100.0)]);
        assert_eq!(rows[1][0], "Score:");
        assert!(view.flashes.contains(&"Big air!".to_string()));
        assert_eq!(view.memory.events, 1);
        let result = extension_result(Some(&state), 0, &tr).unwrap();
        assert_eq!(result.score_text.unwrap(), format!("{:.1}", score.total));
        assert_eq!(result.detail.len(), 7);
        assert_eq!(extension_result_time("freestyle", 2, Some(&json!({ "left": 30 }))), Some(90.0));
    }
}
