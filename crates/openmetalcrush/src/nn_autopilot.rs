//! Neural-network autopilot option for OpenMetalCrush (OMC addition).
//!
//! Named policy snapshots are embedded (`assets/nn_versions/`). Options, Advanced, Computer trucks: the
//! "Computer trucks drive as" selector exposes `<Best>`, `<Hash it up>`, `Same as Physics`, `MTM1`, `MTM2`,
//! `EVO`, `OMTM2 - Stock`, `OMTM2 - NN3 Cruiser (Polite)`, `OMTM2 - NN7 Workhorse (Reliable)` and
//! `OMTM2 - NN8 Brawler (Best)`; `<Hash it up>` is the default (a per-truck pick of NN3/NN7/NN8 from the truck
//! model name). A `--nn-policy <file.json>` command line option overrides the embedded policy and
//! `--nn-trucks player|cpu|both` overrides who it drives for that run.
//!
//! At race init the map-signature heads (setup, pace, line) are probed once from a single-truck session, exactly as
//! `ai-lab run` does, and the selected trucks are driven by the neural policy. Replays and network races skip it.

use crate::cli::Args;
use omc_sim::init::{SessionInit, TruckSetupInit};
use omc_sim::neural_driver::NeuralPolicy;
use omc_sim::Session;
use std::sync::OnceLock;

struct EmbeddedVersion {
    id: &'static str,
    json: &'static str,
}

/// Newest first; ids/order must match `omc_rules::settings::NN_AUTOPILOT_VERSIONS`.
const EMBEDDED_VERSIONS: &[EmbeddedVersion] = &[
    EmbeddedVersion { id: "nn8", json: include_str!("../assets/nn_versions/NN8_traffic_selector_v2.json") },
    EmbeddedVersion { id: "nn7", json: include_str!("../assets/nn_versions/NN7_weather_traffic_v1.json") },
    EmbeddedVersion { id: "nn6", json: include_str!("../assets/nn_versions/NN6_setup_pace_line.json") },
    EmbeddedVersion { id: "nn5", json: include_str!("../assets/nn_versions/NN5_pace106_setup.json") },
    EmbeddedVersion { id: "nn4", json: include_str!("../assets/nn_versions/NN4_setup_fast.json") },
    EmbeddedVersion { id: "nn3", json: include_str!("../assets/nn_versions/NN3_robust2.json") },
    EmbeddedVersion { id: "nn2", json: include_str!("../assets/nn_versions/NN2_attn78.json") },
    EmbeddedVersion { id: "nn1", json: include_str!("../assets/nn_versions/NN1_attention_start.json") },
];
static VERSION_POLICIES: OnceLock<Vec<OnceLock<Option<NeuralPolicy>>>> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Player,
    Cpu,
    Both,
}

impl Who {
    pub fn parse(s: &str) -> Option<Who> {
        match s.to_ascii_lowercase().as_str() {
            "player" => Some(Who::Player),
            "cpu" => Some(Who::Cpu),
            "both" => Some(Who::Both),
            _ => None,
        }
    }
    fn drives_player(self) -> bool {
        matches!(self, Who::Player | Who::Both)
    }
    fn drives_cpu(self) -> bool {
        matches!(self, Who::Cpu | Who::Both)
    }
    fn from_setting(selection: &str) -> Option<Who> {
        if selection.is_empty() || selection == omc_rules::settings::NN_AUTOPILOT_OFF {
            None
        } else {
            Some(Who::Cpu)
        }
    }
}

struct Runtime {
    external_policy: Option<NeuralPolicy>,
    cli_who: Option<Who>,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();

/// Read the CLI neural options once at startup. An invalid policy file is a startup error so a typo never silently
/// leaves the game on the old driver.
pub fn init(args: &Args) -> Result<(), String> {
    let cli_who = match args.nn_trucks.as_str() {
        "" => None,
        s => Some(Who::parse(s).ok_or_else(|| format!("--nn-trucks must be player, cpu or both (got {s})"))?),
    };
    let external_policy = match &args.nn_policy {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("--nn-policy {path}: {e}"))?;
            let p: NeuralPolicy = serde_json::from_str(&text).map_err(|e| format!("--nn-policy {path}: {e}"))?;
            if !p.valid() {
                return Err(format!("--nn-policy {path}: invalid neural policy"));
            }
            Some(p)
        }
        None => None,
    };
    let _ = RUNTIME.set(Runtime { external_policy, cli_who });
    Ok(())
}

/// The three snapshots mixed by "Hash it up", in the order their hash slots map to.
pub const HASH_POLICIES: [&str; 3] = ["nn3", "nn7", "nn8"];

/// A simple, stable hash of the truck model name (case-insensitive), never the AI driver's name.
fn hash_index(truck_name: &str) -> usize {
    let mut h: u32 = 2166136261;
    for b in truck_name.trim().to_ascii_uppercase().bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    (h % HASH_POLICIES.len() as u32) as usize
}

/// The embedded snapshot id this truck model gets in "Hash it up" mode.
pub fn hash_policy_id(truck_name: &str) -> &'static str {
    HASH_POLICIES[hash_index(truck_name)]
}

/// The one-word AI nickname this truck model gets in "Hash it up" mode.
pub fn hash_ai_name(truck_name: &str) -> &'static str {
    let id = hash_policy_id(truck_name);
    omc_rules::settings::NN_AUTOPILOT_VERSIONS
        .iter()
        .find(|v| v.id == id)
        .map(|v| v.nickname)
        .unwrap_or("Brawler")
}

/// Index of the selected menu snapshot. Legacy/empty/unknown ids and the old `<Latest>` alias resolve to the
/// best/first menu snapshot (NN8), so settings from older builds cannot silently run a hidden snapshot.
fn selected_index(selection: &str) -> Option<usize> {
    let first = *omc_rules::settings::NN_AUTOPILOT_MENU.first()?;
    let id = if omc_rules::settings::NN_AUTOPILOT_MENU.contains(&selection) { selection } else { first };
    EMBEDDED_VERSIONS.iter().position(|v| v.id == id)
}

fn embedded(selection: &str) -> Option<&'static NeuralPolicy> {
    let cache = VERSION_POLICIES.get_or_init(|| (0..EMBEDDED_VERSIONS.len()).map(|_| OnceLock::new()).collect());
    let idx = selected_index(selection)?;
    cache[idx]
        .get_or_init(|| {
            let p: NeuralPolicy = serde_json::from_str(EMBEDDED_VERSIONS[idx].json).ok()?;
            p.valid().then_some(p)
        })
        .as_ref()
}

/// Resolve who the neural option drives: an explicit `--nn-policy` file uses its CLI truck choice (player by
/// default); `--nn-trucks` alone overrides who drives the embedded policy; otherwise the Options setting decides.
fn resolve_who(setting: &str, has_external_policy: bool, cli_who: Option<Who>) -> Option<Who> {
    if has_external_policy {
        return Some(cli_who.unwrap_or(Who::Player));
    }
    cli_who.or_else(|| Who::from_setting(setting))
}

/// The neural policy and truck selection for a race, or None when off.
fn active(setting: &str) -> Option<(Who, &'static NeuralPolicy)> {
    let rt = RUNTIME.get();
    let has_external = rt.is_some_and(|r| r.external_policy.is_some());
    let who = resolve_who(setting, has_external, rt.and_then(|r| r.cli_who))?;
    if let Some(r) = rt {
        if let Some(p) = r.external_policy.as_ref() {
            return Some((who, p));
        }
    }
    Some((who, embedded(setting)?))
}

fn mask_for(n: usize, player_slot: Option<usize>, who: Who) -> Vec<bool> {
    (0..n)
        .map(|i| {
            let is_player = Some(i) == player_slot;
            (is_player && who.drives_player()) || (!is_player && who.drives_cpu())
        })
        .collect()
}

/// Whether the neural option is active for a race with these settings.
pub fn enabled(setting: &str) -> bool {
    setting == omc_rules::settings::NN_AUTOPILOT_HASH || active(setting).is_some()
}

fn probe_features(init: &SessionInit) -> Option<Vec<f64>> {
    let mut probe_init = init.clone();
    probe_init.trucks.truncate(1);
    Session::new(probe_init).ok().map(|probe| probe.neural_features(0))
}

/// Latch the policy's map-signature heads from the probe features; returns the chosen truck setup, if any.
fn fix_selectors(policy: &mut NeuralPolicy, feats: &[f64]) -> Option<TruckSetupInit> {
    let mut setup = None;
    if policy.has_setup_selector() {
        if let Some((transfer, tire_cut, suspension)) = policy.setup_choice(feats) {
            setup = serde_json::from_value::<TruckSetupInit>(serde_json::json!({
                "transferSetting": transfer, "tireCut": tire_cut, "suspension": suspension
            }))
            .ok();
        }
    }
    if policy.has_pace_selector() {
        if let Some(b) = policy.pace_choice(feats) {
            policy.pace_fixed = Some(b);
        }
    }
    if policy.has_line_selector() {
        if let Some(b) = policy.line_choice(feats) {
            policy.line_fixed = Some(b);
        }
    }
    if policy.has_traffic_scale_selector() {
        if let Some((a, b)) = policy.traffic_style_choice(feats) {
            policy.traffic_scale_fixed = Some(a);
            policy.traffic_alt_scale_fixed = Some(b);
        }
    }
    setup
}

/// When the off-by-default nickname option is on in `<Hash it up>` mode, each computer truck's race-entrant
/// name becomes the nickname of the NN its truck model hashes to. Other NN selections, the player, and network
/// races keep their names.
pub fn apply_nn_driver_names(
    entrants: &mut [omc_rules::race_setup::Entrant],
    settings: &omc_rules::settings::Settings,
    net_race: bool,
) {
    if net_race || !settings.nn_autopilot_names || settings.nn_autopilot != omc_rules::settings::NN_AUTOPILOT_HASH {
        return;
    }
    for e in entrants.iter_mut().filter(|e| !e.player) {
        e.name = hash_ai_name(&e.file).to_string();
    }
}

/// Attach the selected neural policy and its per-truck mask to a session init. `player_slot` is the truck index of
/// the player (`None` for a spectator/demo without one). `truck_names` are the trucks' model names in session
/// order, used by "Hash it up" (never the driver names). Does nothing when no policy/selection was made.
pub fn apply_to_init(init: &mut SessionInit, player_slot: Option<usize>, setting: &str, truck_names: &[String]) {
    let rt = RUNTIME.get();
    let has_external = rt.is_some_and(|r| r.external_policy.is_some());
    if !has_external && setting == omc_rules::settings::NN_AUTOPILOT_HASH {
        let Some(who) = resolve_who(setting, false, rt.and_then(|r| r.cli_who)) else { return };
        let mask = mask_for(init.trucks.len(), player_slot, who);
        if !mask.iter().any(|x| *x) {
            return;
        }
        let feats = probe_features(init);
        let prepared: Vec<(&'static str, NeuralPolicy, Option<TruckSetupInit>)> = HASH_POLICIES
            .iter()
            .map(|&id| {
                let mut p = embedded(id).expect("Hash it up snapshots are embedded").clone();
                let setup = feats.as_deref().and_then(|f| fix_selectors(&mut p, f));
                (id, p, setup)
            })
            .collect();
        let mut per_truck = Vec::with_capacity(init.trucks.len());
        let mut counts = [0usize; 3];
        for i in 0..init.trucks.len() {
            if !mask[i] {
                per_truck.push(None);
                continue;
            }
            let name = truck_names.get(i).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("truck-{i}"));
            let id = hash_policy_id(&name);
            let slot = HASH_POLICIES.iter().position(|&x| x == id).unwrap_or(0);
            counts[slot] += 1;
            let (_, p, setup) = prepared.iter().find(|(pid, _, _)| *pid == id).expect("hash id is prepared");
            if let Some(s) = setup {
                init.trucks[i].setup = Some(s.clone());
            }
            per_truck.push(Some(p.clone()));
        }
        if let Some(i) = player_slot {
            if mask.get(i).copied().unwrap_or(false) {
                init.trucks[i].autopilot = true;
            }
        }
        eprintln!(
            "neural autopilot: Hash it up -> Cruiser (NN3) {} / Workhorse (NN7) {} / Brawler (NN8) {} ({} of {} truck(s))",
            counts[0], counts[1], counts[2], mask.iter().filter(|m| **m).count(), mask.len()
        );
        init.ai_neural = None;
        init.ai_neural_mask = None;
        init.ai_neural_trucks = Some(per_truck);
        return;
    }
    let Some((who, base)) = active(setting) else { return };
    let mask = mask_for(init.trucks.len(), player_slot, who);
    if !mask.iter().any(|x| *x) {
        return;
    }
    let mut policy = base.clone();
    // Probe the map's single-truck signature for the setup/pace/line heads, as ai-lab's `run_track` does.
    if let Some(feats) = probe_features(init) {
        if let Some(setup) = fix_selectors(&mut policy, &feats) {
            for (i, t) in init.trucks.iter_mut().enumerate() {
                if mask[i] {
                    t.setup = Some(setup.clone());
                }
            }
        }
    }
    if let Some(i) = player_slot {
        if mask.get(i).copied().unwrap_or(false) {
            init.trucks[i].autopilot = true;
        }
    }
    eprintln!("neural autopilot: driving {} of {} truck(s)", mask.iter().filter(|m| **m).count(), mask.len());
    init.ai_neural = Some(policy);
    init.ai_neural_mask = Some(mask);
    init.ai_neural_trucks = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_and_setting_map() {
        assert_eq!(Who::parse("player"), Some(Who::Player));
        assert_eq!(Who::parse("CPU"), Some(Who::Cpu));
        assert_eq!(Who::parse("both"), Some(Who::Both));
        assert_eq!(Who::parse("nobody"), None);
        assert!(Who::Player.drives_player() && !Who::Player.drives_cpu());
        assert!(!Who::Cpu.drives_player() && Who::Cpu.drives_cpu());
        assert!(Who::Both.drives_player() && Who::Both.drives_cpu());
        assert_eq!(Who::from_setting(omc_rules::settings::NN_AUTOPILOT_OFF), None);
        assert_eq!(Who::from_setting(omc_rules::settings::NN_AUTOPILOT_LATEST), Some(Who::Cpu));
        assert_eq!(Who::from_setting(omc_rules::settings::NN_AUTOPILOT_HASH), Some(Who::Cpu));
        assert_eq!(Who::from_setting("nn4"), Some(Who::Cpu));
    }

    #[test]
    fn embedded_policy_and_options_setting_work() {
        let p = embedded(omc_rules::settings::NN_AUTOPILOT_LATEST).expect("embedded neural policy parses and validates");
        assert!(p.has_setup_selector());
        assert!(p.has_pace_selector());
        assert!(p.has_line_selector());
        // Capability with the CLI silent: the Options setting switches the embedded policy on.
        let _ = RUNTIME.set(Runtime { external_policy: None, cli_who: None });
        assert!(!enabled(omc_rules::settings::NN_AUTOPILOT_OFF));
        assert!(enabled(omc_rules::settings::NN_AUTOPILOT_LATEST));
        assert!(enabled(omc_rules::settings::NN_AUTOPILOT_HASH));
        let (who, _p) = active(omc_rules::settings::NN_AUTOPILOT_LATEST).expect("latest enables embedded policy");
        assert_eq!(who, Who::Cpu);
        assert!(embedded("nn7").is_some());
        assert!(embedded("nn1").is_some());
        // Precedence: a CLI policy file uses its truck choice; --nn-trucks overrides the embedded setting.
        assert_eq!(resolve_who(omc_rules::settings::NN_AUTOPILOT_OFF, true, None), Some(Who::Player));
        assert_eq!(resolve_who(omc_rules::settings::NN_AUTOPILOT_OFF, true, Some(Who::Cpu)), Some(Who::Cpu));
        assert_eq!(resolve_who(omc_rules::settings::NN_AUTOPILOT_LATEST, false, Some(Who::Both)), Some(Who::Both));
        assert_eq!(resolve_who(omc_rules::settings::NN_AUTOPILOT_OFF, false, None), None);
    }

    #[test]
    fn latest_resolves_to_nn8_and_default_is_hash() {
        assert_eq!(omc_rules::settings::NN_AUTOPILOT_MENU[0], "nn8");
        assert_eq!(selected_index(omc_rules::settings::NN_AUTOPILOT_LATEST), Some(0));
        assert_eq!(selected_index(""), Some(0));
        assert_eq!(selected_index("unknown"), Some(0));
        assert_eq!(selected_index("nn8"), Some(0));
        let d = omc_rules::settings::Settings::default();
        assert_eq!(d.nn_autopilot, omc_rules::settings::NN_AUTOPILOT_HASH);
        assert!(!d.nn_autopilot_names);
        let p = embedded(omc_rules::settings::NN_AUTOPILOT_LATEST).expect("latest is NN8");
        assert!(p.has_traffic_scale_selector());
    }

    #[test]
    fn options_setting_round_trips_in_settings_json() {
        let mut s: omc_rules::settings::Settings = serde_json::from_value(serde_json::json!({ "nnAutopilot": "nn7" })).unwrap();
        assert_eq!(s.nn_autopilot, "nn7");
        let mut default_json = serde_json::to_value(omc_rules::settings::Settings::default()).unwrap();
        assert_eq!(default_json.get("nnAutopilot").and_then(|x| x.as_str()), Some(omc_rules::settings::NN_AUTOPILOT_HASH));
        assert_eq!(default_json.get("nnAutopilotNames").and_then(|x| x.as_bool()), Some(false));
        default_json["nnAutopilotNames"] = serde_json::json!(true);
        let parsed: omc_rules::settings::Settings = serde_json::from_value(default_json).unwrap();
        assert!(parsed.nn_autopilot_names);
        s.nn_autopilot = "off".into();
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v.get("nnAutopilot").and_then(|x| x.as_str()), Some("off"));
        // Every exposed menu id has an embedded snapshot, newest first.
        assert_eq!(omc_rules::settings::NN_AUTOPILOT_VERSIONS.len(), EMBEDDED_VERSIONS.len());
        for (a, b) in omc_rules::settings::NN_AUTOPILOT_VERSIONS.iter().zip(EMBEDDED_VERSIONS) {
            assert_eq!(a.id, b.id);
        }
        for v in omc_rules::settings::NN_AUTOPILOT_VERSIONS {
            assert!(embedded(v.id).is_some(), "snapshot {} parses and validates", v.id);
        }
        assert_eq!(omc_rules::settings::NN_AUTOPILOT_MENU, ["nn8", "nn7", "nn3"]);
    }

    #[test]
    fn hash_it_up_uses_truck_name_only_and_the_three_menu_snapshots() {
        let a = hash_policy_id("BIGFOOT.TRK");
        assert_eq!(a, hash_policy_id("bigfoot.trk"), "truck names hash case-insensitively");
        let mut seen = std::collections::BTreeSet::new();
        for name in ["BIGFOOT.TRK", "CRUSHER.TRK", "GRAVE.DIGGER.TRK", "MUDZILLA.TRK", "VTROD.TRK", "STREET.TRK", "TRAIL.TRK", "RAMMER.TRK"] {
            let id = hash_policy_id(name);
            assert!(HASH_POLICIES.contains(&id));
            seen.insert(id);
            let nick = hash_ai_name(name);
            let v = omc_rules::settings::NN_AUTOPILOT_VERSIONS.iter().find(|v| v.id == id).unwrap();
            assert_eq!(nick, v.nickname);
        }
        assert_eq!(seen.len(), 3, "sample grid spans all three snapshots");
    }

    #[test]
    fn nn_nickname_option_is_off_by_default_and_names_cpu_drivers() {
        let entrant = |name: &str, file: &str, player: bool, slot: usize| omc_rules::race_setup::Entrant { name: name.into(), file: file.into(), player, slot };
        let grid = vec![
            entrant("Sam", "BIGFOOT.TRK", true, 0),
            entrant("Mark", "CRUSHER.TRK", false, 1),
            entrant("Greg", "TRAIL.TRK", false, 2),
            entrant("Rich", "RAMMER.TRK", false, 3),
        ];
        let mut s = omc_rules::settings::Settings::default();
        assert_eq!(s.nn_autopilot, omc_rules::settings::NN_AUTOPILOT_HASH);
        assert!(!s.nn_autopilot_names);
        let mut default_grid = grid.clone();
        apply_nn_driver_names(&mut default_grid, &s, false);
        assert_eq!(default_grid.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Sam", "Mark", "Greg", "Rich"]);
        s.nn_autopilot_names = true;
        let mut grid = grid;
        apply_nn_driver_names(&mut grid, &s, false);
        assert_eq!(grid[0].name, "Sam", "the player keeps their driver name");
        for e in &grid[1..] {
            assert_eq!(e.name, hash_ai_name(&e.file));
            assert!(["Workhorse", "Cruiser", "Brawler"].contains(&e.name.as_str()));
            assert_ne!(e.name, "Mark");
            assert_ne!(e.name, "Greg");
            assert_ne!(e.name, "Rich");
        }
        // The same truck file keeps its AI name even if the stock AI driver name changes.
        let mut other = vec![entrant("Someone Else", "CRUSHER.TRK", false, 1)];
        apply_nn_driver_names(&mut other, &s, false);
        assert_eq!(other[0].name, hash_ai_name("CRUSHER.TRK"));
        // Single-NN choices keep their normal driver names even when the nickname option is on.
        for single_id in ["nn3", "nn7", "nn8", omc_rules::settings::NN_AUTOPILOT_LATEST] {
            s.nn_autopilot = single_id.into();
            let mut single = vec![entrant("Mark", "CRUSHER.TRK", false, 1), entrant("Ann", "BIGFOOT.TRK", false, 2)];
            apply_nn_driver_names(&mut single, &s, false);
            assert_eq!(single[0].name, "Mark", "{single_id} keeps its driver name");
            assert_eq!(single[1].name, "Ann", "{single_id} keeps its driver name");
        }
        // Network races keep names even in Hash it up.
        s.nn_autopilot = omc_rules::settings::NN_AUTOPILOT_HASH.into();
        let mut net = vec![entrant("Mark", "CRUSHER.TRK", false, 1)];
        apply_nn_driver_names(&mut net, &s, true);
        assert_eq!(net[0].name, "Mark");
        s.nn_autopilot = omc_rules::settings::NN_AUTOPILOT_OFF.into();
        let mut stock = vec![entrant("Mark", "CRUSHER.TRK", false, 1)];
        apply_nn_driver_names(&mut stock, &s, false);
        assert_eq!(stock[0].name, "Mark");
    }

    #[test]
    fn hash_it_up_attaches_one_policy_per_truck() {
        let mut init: SessionInit = serde_json::from_value(serde_json::json!({
            "trucks": [
                {"truck": {}, "start": {"pos": [0.0, 0.0, 0.0]}},
                {"truck": {}, "start": {"pos": [10.0, 0.0, 0.0]}},
                {"truck": {}, "start": {"pos": [20.0, 0.0, 0.0]}}
            ],
            "boxes": []
        })).unwrap();
        let names: Vec<String> = vec!["BIGFOOT.TRK".into(), "CRUSHER.TRK".into(), "TRAIL.TRK".into()];
        let _ = RUNTIME.set(Runtime { external_policy: None, cli_who: None });
        apply_to_init(&mut init, Some(0), omc_rules::settings::NN_AUTOPILOT_HASH, &names);
        let per = init.ai_neural_trucks.as_ref().expect("per-truck policies");
        assert_eq!(per.len(), 3);
        assert!(per[0].is_none(), "player slot 0 stays human when who = Cpu");
        assert!(per[1].is_some() && per[2].is_some(), "computer trucks get their hashed policy");
        assert!(init.ai_neural.is_none());
    }

    #[test]
    fn mask_selection_covers_player_cpu_and_both() {
        assert_eq!(mask_for(3, Some(1), Who::Player), vec![false, true, false]);
        assert_eq!(mask_for(3, Some(1), Who::Cpu), vec![true, false, true]);
        assert_eq!(mask_for(3, Some(1), Who::Both), vec![true, true, true]);
        assert_eq!(mask_for(2, None, Who::Player), vec![false, false]);
        assert_eq!(mask_for(2, None, Who::Cpu), vec![true, true]);
    }
}
