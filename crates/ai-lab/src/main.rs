//! ai-lab: headless computer-truck racing lab for OpenMetalCrush.
//!
//! `ai-lab list` lists the levels inside track PODs.
//! `ai-lab run` mounts each POD over the MTM2 install, builds the track without a window or GPU, runs the race
//! session with every truck on autopilot, and writes JSON results.
//! `ai-lab tune` searches small steering/speed tunings and per-segment pace profiles per track using many rollouts.
//! `ai-lab report` turns JSON results into a self-contained HTML dashboard.
//! `ai-lab trace` / `inspect` show a race timeline and a track's course and checkpoints.

use omc_assets::install::{find_case_insensitive, mount_file, mount_install};
use omc_assets::pod_set::PodSet;
use omc_assets::session::{session_init, InitOptions};
use omc_assets::track::{build_track, BuildOptions};
use omc_sim::session::{Session, TruckContactEvent};
use omc_sim::{SessionInit, StepInput};
use openphotex_sim::mtm2::{hypot2, Mtm2Ground};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

mod neural;
mod report;
mod tuning;

const BIGFOOT: &str = "BIGFOOT.TRK";
pub const FT_S_TO_MPH: f64 = 3600.0 / 5280.0;

#[derive(Clone, Debug)]
pub struct Args {
    pub cmd: String,
    pub install: PathBuf,
    pub tracks: PathBuf,
    pub out: PathBuf,
    pub only: Option<String>,
    pub laps: f64,
    pub max_seconds: f64,
    pub workers: usize,
    pub rules: String,
    pub difficulty: i32,
    pub weather: i32,
    pub weathers: Vec<i32>,
    pub ai_speed: f64,
    pub single: bool,
    pub trials: usize,
    pub report: Option<PathBuf>,
    pub history: Option<PathBuf>,
    pub truck: usize,
    pub trace_every: f64,
    pub tune: Tuning,
    pub profiles: Option<PathBuf>,
    pub profiles_out: Option<PathBuf>,
    pub seed: u64,
    pub tune_timeout: Option<f64>,
    pub tire_cut: Option<i32>,
    pub suspension: Option<i32>,
    pub transfer: Option<i32>,
    pub nn: Option<PathBuf>,
    pub nn_out: Option<PathBuf>,
    pub nn_epochs: usize,
    pub nn_hidden: Vec<usize>,
    pub nn_every: u64,
    pub nn_samples: usize,
    pub nn_dagger_rounds: usize,
    pub perturb: f64,
    pub nn_per_track: bool,
    pub nn_candidates: usize,
    pub nn_focus: Option<String>,
    pub nn_focus_weight: usize,
    pub nn_speed_target_scale: f64,
    pub nn_policy_teacher: Option<PathBuf>,
    pub nn_lr: f64,
    pub nn_freeze_hidden: bool,
    pub nn_attn: bool,
    pub n_trucks: usize,
    pub nn_mask: Option<String>,
    /// Per-truck driver lineup for mixed-policy races: comma-separated `count=policy` entries
    /// (`stock`, or a NeuralPolicy JSON path; a path may also be a per-track `policies` map).
    pub nn_lineup: Option<String>,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            cmd: String::new(),
            install: PathBuf::from("../MTM2"),
            tracks: PathBuf::from("../MTM2/offlineraceabletracks"),
            out: PathBuf::from("ai-lab-out/results.json"),
            only: None,
            laps: 1.0,
            max_seconds: 600.0,
            workers: 0,
            rules: "omtm2".into(),
            difficulty: 2,
            weather: 0,
            weathers: Vec::new(),
            ai_speed: 100.0,
            single: false,
            trials: 60,
            report: Some(PathBuf::from("ai-lab-out/report.html")),
            history: Some(PathBuf::from("ai-lab-out/history.jsonl")),
            truck: 0,
            trace_every: 1.0,
            tune: Tuning::default(),
            profiles: None,
            profiles_out: None,
            seed: 1,
            tune_timeout: None,
            tire_cut: None,
            suspension: None,
            transfer: None,
            nn: None,
            nn_out: None,
            nn_epochs: 12,
            nn_hidden: vec![64, 48],
            nn_every: 6,
            nn_samples: 5000,
            nn_dagger_rounds: 2,
            perturb: 0.0,
            nn_per_track: false,
            nn_candidates: 3,
            nn_focus: None,
            nn_focus_weight: 5,
            nn_speed_target_scale: 1.0,
            nn_policy_teacher: None,
            nn_lr: 0.003,
            nn_freeze_hidden: false,
            nn_attn: false,
            n_trucks: 0,
            nn_mask: None,
            nn_lineup: None,
        }
    }
}

fn parse_args() -> Args {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    a.cmd = it.next().unwrap_or_else(|| "run".into());
    while let Some(k) = it.next() {
        let mut val = |name: &str| it.next().unwrap_or_else(|| panic!("{name} needs a value"));
        match k.as_str() {
            "--install" => a.install = PathBuf::from(val("--install")),
            "--tracks" => a.tracks = PathBuf::from(val("--tracks")),
            "--out" => a.out = PathBuf::from(val("--out")),
            "--only" => a.only = Some(val("--only")),
            "--laps" => a.laps = val("--laps").parse().expect("laps"),
            "--max-seconds" => a.max_seconds = val("--max-seconds").parse().expect("max seconds"),
            "--workers" => a.workers = val("--workers").parse().expect("workers"),
            "--rules" => a.rules = val("--rules"),
            "--difficulty" => a.difficulty = val("--difficulty").parse().expect("difficulty"),
            "--weather" => a.weather = val("--weather").parse().expect("weather"),
            "--weathers" => a.weathers = val("--weathers").split(',').filter_map(|x| x.trim().parse().ok()).collect(),
            "--ai-speed" => a.ai_speed = val("--ai-speed").parse().expect("ai speed"),
            "--trials" => a.trials = val("--trials").parse().expect("trials"),
            "--report" => a.report = Some(PathBuf::from(val("--report"))),
            "--history" => a.history = Some(PathBuf::from(val("--history"))),
            "--truck" => a.truck = val("--truck").parse().expect("truck"),
            "--trace-every" => a.trace_every = val("--trace-every").parse().expect("trace every"),
            "--pace" => a.tune.pace_scale = Some(val("--pace").parse().expect("pace")),
            "--pace-floor" => a.tune.pace_floor = Some(val("--pace-floor").parse().expect("pace floor")),
            "--pace-drop" => a.tune.pace_drop = Some(val("--pace-drop").parse().expect("pace drop")),
            "--pace-gain" => a.tune.pace_gain = Some(val("--pace-gain").parse().expect("pace gain")),
            "--avoid-steer" => a.tune.avoid_steer = Some(val("--avoid-steer").parse().expect("avoid steer")),
            "--avoid-look" => a.tune.avoid_look_s = Some(val("--avoid-look").parse().expect("avoid look")),
            "--avoid-margin" => a.tune.avoid_margin_ft = Some(val("--avoid-margin").parse().expect("avoid margin")),
            "--no-pace-learn" => a.tune.pace_learn = Some(false),
            "--no-extra" => a.tune.extra_drivers = Some(false),
            "--no-control" => { a.tune.extra_drivers = Some(true); a.tune.use_control = Some(false); }
            "--no-recovery" => { a.tune.extra_drivers = Some(true); a.tune.use_recovery = Some(false); }
            "--no-pace" => { a.tune.extra_drivers = Some(true); a.tune.use_pace = Some(false); }
            "--profiles" => a.profiles = Some(PathBuf::from(val("--profiles"))),
            "--profiles-out" => a.profiles_out = Some(PathBuf::from(val("--profiles-out"))),
            "--seed" => a.seed = val("--seed").parse().expect("seed"),
            "--tune-timeout" => a.tune_timeout = Some(val("--tune-timeout").parse().expect("tune timeout")),
            "--tire-cut" => a.tire_cut = Some(val("--tire-cut").parse().expect("tire cut")),
            "--suspension" => a.suspension = Some(val("--suspension").parse().expect("suspension")),
            "--transfer" => a.transfer = Some(val("--transfer").parse().expect("transfer")),
            "--nn" => a.nn = Some(PathBuf::from(val("--nn"))),
            "--nn-out" => a.nn_out = Some(PathBuf::from(val("--nn-out"))),
            "--nn-epochs" => a.nn_epochs = val("--nn-epochs").parse().expect("nn epochs"),
            "--nn-hidden" => a.nn_hidden = val("--nn-hidden").split(',').filter_map(|x| x.trim().parse().ok()).collect(),
            "--nn-every" => a.nn_every = val("--nn-every").parse().expect("nn every"),
            "--nn-samples" => a.nn_samples = val("--nn-samples").parse().expect("nn samples"),
            "--nn-dagger-rounds" => a.nn_dagger_rounds = val("--nn-dagger-rounds").parse().expect("nn dagger rounds"),
            "--perturb" => a.perturb = val("--perturb").parse().expect("perturb scale"),
            "--nn-per-track" => a.nn_per_track = true,
            "--nn-candidates" => a.nn_candidates = val("--nn-candidates").parse().expect("nn candidates"),
            "--nn-focus" => a.nn_focus = Some(val("--nn-focus")),
            "--nn-focus-weight" => a.nn_focus_weight = val("--nn-focus-weight").parse().expect("nn focus weight"),
            "--nn-speed-target-scale" => a.nn_speed_target_scale = val("--nn-speed-target-scale").parse().expect("nn speed target scale"),
            "--nn-policy-teacher" => a.nn_policy_teacher = Some(PathBuf::from(val("--nn-policy-teacher"))),
            "--nn-lr" => a.nn_lr = val("--nn-lr").parse().expect("nn lr"),
            "--nn-freeze-hidden" => a.nn_freeze_hidden = true,
            "--nn-attn" => a.nn_attn = true,
            "--trucks" => a.n_trucks = val("--trucks").parse().expect("trucks"),
            "--nn-mask" => a.nn_mask = Some(val("--nn-mask")),
            "--nn-lineup" => a.nn_lineup = Some(val("--nn-lineup")),
            "--single" => a.single = true,
            other => panic!("unknown option {other}"),
        }
    }
    a
}

pub type Tuning = omc_sim::cpu_pace::AiTuning;

/// Put a tuning into a session init.
pub fn apply_tuning(init: &mut SessionInit, t: &Tuning) {
    init.ai_tuning = Some(t.clone());
}

/// Load a neural driver policy JSON, if `--nn` names one.
pub fn neural_policy(args: &Args) -> Option<omc_sim::neural_driver::NeuralPolicy> {
    let path = args.nn.as_ref()?;
    let text = std::fs::read_to_string(path).ok()?;
    let p: omc_sim::neural_driver::NeuralPolicy = serde_json::from_str(&text).ok()?;
    p.valid().then_some(p)
}

/// Load a neural policy JSON for a track: either a single policy file or a per-track map under `policies`.
pub fn neural_policy_at(path: &Path, key: &str) -> Option<omc_sim::neural_driver::NeuralPolicy> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    if let Some(map) = value.get("policies").and_then(|v| v.as_object()) {
        let p = map.get(key).or_else(|| {
            let base = key.rsplit('/').next().unwrap_or(key);
            map.iter().find(|(k, _)| k.rsplit('/').next().is_some_and(|b| b.eq_ignore_ascii_case(base))).map(|(_, v)| v)
        })?;
        let pol: omc_sim::neural_driver::NeuralPolicy = serde_json::from_value(p.clone()).ok()?;
        return pol.valid().then_some(pol);
    }
    let p: omc_sim::neural_driver::NeuralPolicy = serde_json::from_value(value).ok()?;
    p.valid().then_some(p)
}

/// Load the neural policy for a track (`--nn`): either a single policy file or a per-track map.
pub fn neural_policy_for(args: &Args, key: &str) -> Option<omc_sim::neural_driver::NeuralPolicy> {
    neural_policy_at(args.nn.as_ref()?, key)
}

#[derive(Clone, Debug)]
enum LineupDriver {
    Stock,
    Neural(PathBuf),
}

/// Parse `--nn-lineup` (`count=stock|policy.json`, comma-separated; a bare token means one truck).
fn parse_lineup(spec: &str) -> Result<Vec<(usize, LineupDriver)>, String> {
    let mut out = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() { continue; }
        let (count, tok) = match part.split_once('=') {
            Some((n, t)) => {
                let c: usize = n.trim().parse().map_err(|_| format!("--nn-lineup: bad truck count in '{part}'"))?;
                (c, t.trim())
            }
            None => (1, part),
        };
        if count == 0 { return Err(format!("--nn-lineup: zero truck count in '{part}'")); }
        let low = tok.to_ascii_lowercase();
        let drv = if matches!(low.as_str(), "stock" | "autopilot" | "old" | "none") {
            LineupDriver::Stock
        } else {
            let path = PathBuf::from(tok);
            if !path.is_file() { return Err(format!("--nn-lineup: policy file not found: {tok}")); }
            LineupDriver::Neural(path)
        };
        out.push((count, drv));
    }
    if out.is_empty() { return Err("--nn-lineup: empty lineup".into()); }
    Ok(out)
}

/// Probe a lineup policy's map-signature selectors (setup/pace/line) on a single-truck session.
fn configure_lineup_policy(
    args: &Args,
    path: &Path,
    key: &str,
    init: &SessionInit,
) -> Result<(omc_sim::neural_driver::NeuralPolicy, Option<omc_sim::init::TruckSetupInit>), String> {
    let mut pol = neural_policy_at(path, key).ok_or_else(|| format!("--nn-lineup: invalid neural policy {}", path.display()))?;
    let mut setup_out = None;
    if pol.has_setup_selector() || pol.has_pace_selector() || pol.has_line_selector() || pol.has_traffic_scale_selector() {
        let mut probe_init = init.clone();
        if probe_init.trucks.len() > 1 { probe_init.trucks.truncate(1); }
        probe_init.ai_neural = Some(pol.clone());
        probe_init.ai_neural_trucks = None;
        probe_init.ai_neural_mask = Some(vec![true]);
        if let Ok(probe) = Session::new(probe_init) {
            let feats = probe.neural_features(0);
            if pol.has_traffic_scale_selector() {
                if let Some((sa, sb)) = pol.traffic_style_choice(&feats) { pol.traffic_scale_fixed = Some(sa); pol.traffic_alt_scale_fixed = Some(sb); }
            }
            if pol.has_setup_selector() && args.tire_cut.is_none() && args.suspension.is_none() && args.transfer.is_none() {
                if let Some((transfer, tire_cut, suspension)) = pol.setup_choice(&feats) {
                    let setup: omc_sim::init::TruckSetupInit = serde_json::from_value(serde_json::json!({
                        "transferSetting": transfer, "tireCut": tire_cut, "suspension": suspension
                    })).expect("setup");
                    setup_out = Some(setup);
                }
            }
            if pol.has_pace_selector() {
                if let Some(b) = pol.pace_choice(&feats) { pol.pace_fixed = Some(b); }
            }
            if pol.has_line_selector() {
                if let Some(b) = pol.line_choice(&feats) { pol.line_fixed = Some(b); }
            }
        }
    }
    Ok((pol, setup_out))
}

/// Assign a `--nn-lineup` to `init`'s trucks and return the per-truck driver labels.
fn apply_lineup(args: &Args, key: &str, init: &mut SessionInit) -> Result<Vec<String>, String> {
    let spec = args.nn_lineup.as_deref().unwrap_or("");
    let choices = parse_lineup(spec)?;
    let n = init.trucks.len();
    let mut slots: Vec<Option<omc_sim::neural_driver::NeuralPolicy>> = vec![None; n];
    let mut labels = vec!["stock".to_string(); n];
    let mut cache: BTreeMap<PathBuf, (omc_sim::neural_driver::NeuralPolicy, Option<omc_sim::init::TruckSetupInit>)> = BTreeMap::new();
    let mut idx = 0usize;
    for (count, drv) in choices {
        for _ in 0..count {
            if idx >= n { break; }
            match &drv {
                LineupDriver::Stock => {}
                LineupDriver::Neural(path) => {
                    if !cache.contains_key(path) {
                        let configured = configure_lineup_policy(args, path, key, init)?;
                        cache.insert(path.clone(), configured);
                    }
                    let (pol, setup) = cache.get(path).expect("cached");
                    if let Some(setup) = setup { init.trucks[idx].setup = Some(setup.clone()); }
                    labels[idx] = path.file_stem().and_then(|s| s.to_str()).unwrap_or("nn").to_string();
                    slots[idx] = Some(pol.clone());
                }
            }
            idx += 1;
        }
    }
    init.ai_neural = None;
    init.ai_neural_mask = None;
    init.ai_neural_trucks = Some(slots);
    Ok(labels)
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Profiles {
    /// Track name (pod/level) to tuning. A JSON object keyed by track name also loads.
    #[serde(default)]
    pub profiles: BTreeMap<String, Tuning>,
}

pub fn load_profiles(path: &Path) -> Profiles {
    let Ok(text) = std::fs::read_to_string(path) else { return Profiles::default() };
    if let Ok(p) = serde_json::from_str::<Profiles>(&text) {
        if !p.profiles.is_empty() {
            return p;
        }
    }
    if let Ok(map) = serde_json::from_str::<BTreeMap<String, Tuning>>(&text) {
        return Profiles { profiles: map };
    }
    Profiles::default()
}

/// Levels (`WORLD\*.SIT/SI2/SI3`, not nested) named by an archive.
fn levels_of(entries: &[openphotex::pod::PodEntry]) -> Vec<String> {
    let mut out = Vec::new();
    for e in entries {
        let n = e.name.replace('/', "\\");
        let u = n.to_uppercase();
        if u.starts_with("WORLD\\") && !u[6..].contains('\\') && [".SIT", ".SI2", ".SI3"].iter().any(|x| u.ends_with(x)) && !out.contains(&n) {
            out.push(n);
        }
    }
    out.sort();
    out
}

fn pods_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pod")))
        .collect();
    v.sort();
    v
}

/// The install's mounts plus the add-on POD first, as the POD manager mounts one.
fn mounted_with(install_folder: &Path, pod: &Path) -> Result<(PodSet, Vec<String>), String> {
    let install = mount_install(install_folder).map_err(|e| format!("install: {e}"))?;
    let name = pod.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let addon = mount_file(pod, &name).map_err(|e| format!("{name}: {e}"))?;
    let levels = levels_of(&addon.archive.entries);
    let mut mounts = vec![addon];
    for key in &install.ini.keys {
        if let Some(path) = find_case_insensitive(&install.folder, key) {
            if let Ok(m) = mount_file(&path, key) {
                mounts.push(m);
            }
        }
    }
    Ok((PodSet::new(mounts), levels))
}

pub fn only_matches(name: &str, only: &Option<String>) -> bool {
    match only {
        None => true,
        Some(o) => o.split(',').any(|w| !w.trim().is_empty() && name.to_lowercase().contains(&w.trim().to_lowercase())),
    }
}

pub fn track_key(pod: &Path, level: &str) -> String {
    let pod_name = pod.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = pod_name.trim_end_matches(".pod").trim_end_matches(".POD");
    format!("{}/{}", stem, level.rsplit('\\').next().unwrap_or(level))
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct TruckRun {
    pub finished: bool,
    pub race_time: f64,
    pub best_lap: f64,
    pub laps: u32,
    pub top_mph: f64,
    pub avg_mph: f64,
    pub missed_events: u32,
    pub heli_events: u32,
    pub heli_s: f64,
    pub stuck_s: f64,
    pub air_s: f64,
    pub rescued: u32,
    pub wraps: u32,
    pub distance_ft: f64,
    pub final_checkpoint: usize,
    pub final_segment: usize,
    pub final_speed_mph: f64,
    pub final_missed: bool,
    pub out_of_race: bool,
    /// Truck-driver label in mixed-policy races (`stock`, or the neural policy file stem).
    #[serde(default)]
    pub policy: String,
    /// Truck-truck contact episodes involving this truck.
    #[serde(default)]
    pub contacts: u32,
    #[serde(default)]
    pub bumps: u32,
    #[serde(default)]
    pub hits: u32,
    /// Hardest truck-truck contact episode involving this truck (closing mph and force).
    #[serde(default)]
    pub max_contact_mph: f64,
    #[serde(default)]
    pub max_contact_force: f64,
    /// Green-flag relative-order swaps this truck made past another truck.
    #[serde(default)]
    pub overtakes: u32,
    /// Time (s) running nose-to-tail behind another truck at <25 mph.
    #[serde(default)]
    pub single_file_s: f64,
    /// Time (s) nearly stopped (<8 mph) with another truck directly ahead.
    #[serde(default)]
    pub queue_s: f64,
}

/// Threshold (ft/s) separating a light bump from a hard hit in a truck-truck contact episode.
pub const HIT_CLOSING_FT_S: f64 = 12.0;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct BlockerProbe {
    pub hold_s: f64,
    pub followers: usize,
    pub passed: usize,
    pub pass_fraction: f64,
    pub mean_pass_s: Option<f64>,
    pub mean_queue_s: f64,
    pub max_queue_s: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct HeliIncident {
    pub t: f64,
    pub truck: usize,
    pub segment: usize,
    pub missed: bool,
    pub speed_mph: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct TruckContactRecord {
    pub a: usize,
    pub b: usize,
    pub start_time: f64,
    pub end_time: f64,
    pub duration_s: f64,
    pub steps: u32,
    pub peak_closing_ft_s: f64,
    pub peak_closing_mph: f64,
    pub peak_force: f64,
    pub impulse: f64,
    pub hull: bool,
    pub wheels: bool,
    pub pos: [f64; 3],
    pub kind: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct TrackResult {
    pub track: String,
    pub pod: String,
    pub status: String,
    pub error: Option<String>,
    pub course_ft: f64,
    pub checkpoints: usize,
    pub segments: usize,
    pub laps: f64,
    pub trucks: usize,
    pub finished_count: usize,
    /// Truck 0: the AI truck the score is about.
    pub truck: TruckRun,
    pub all: Vec<TruckRun>,
    /// Truck-truck contact episodes in this race.
    #[serde(default)]
    pub contacts: Vec<TruckContactRecord>,
    /// Helicopter/rescue starts (for diagnosing whether contact caused them).
    #[serde(default)]
    pub heli_log: Vec<HeliIncident>,
    /// Optional blocker-probe result (`OMC_PROBE_BLOCKER=1`).
    #[serde(default)]
    pub blocker_probe: Option<BlockerProbe>,
    #[serde(default)]
    pub bumps: u32,
    #[serde(default)]
    pub hits: u32,
    pub build_ms: f64,
    pub sim_ms: f64,
    pub steps: u64,
    /// Failure label for the analysis (empty when finished).
    pub failure: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct RunMeta {
    pub label: String,
    pub ai_speed: f64,
    pub rules: String,
    pub difficulty: i32,
    #[serde(default)]
    pub weather: i32,
    pub max_seconds: f64,
    pub laps: f64,
    pub tuning: Tuning,
    pub timestamp: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunFile {
    pub meta: RunMeta,
    pub results: Vec<TrackResult>,
    /// Aggregate: completion rate and mean speed in MPH over finished tracks.
    pub completion_rate: f64,
    pub mean_mph: f64,
    pub median_mph: f64,
    pub finished: usize,
    #[serde(default)]
    pub all_finished_avg: f64,
    /// Tracks where every truck in the field finished.
    #[serde(default)]
    pub all_trucks_finished: usize,
    /// Total trucks finished divided by total trucks started, across all tracks.
    #[serde(default)]
    pub truck_completion_rate: f64,
    /// Mean finish speed over every finishing truck (not just truck 0).
    #[serde(default)]
    pub truck_mean_mph: f64,
    /// Finish-time metrics (primary performance measure; avg_mph is nominal course_ft/time).
    #[serde(default)]
    pub mean_finish_s: f64,
    #[serde(default)]
    pub median_finish_s: f64,
    #[serde(default)]
    pub truck_mean_finish_s: f64,
    #[serde(default)]
    pub truck_median_finish_s: f64,
    /// Tracks where truck 0 finished first (or tied for fastest finish).
    #[serde(default)]
    pub wins: usize,
    #[serde(default)]
    pub field_best_finish_s: f64,
    #[serde(default)]
    pub field_worst_finish_s: f64,
}

pub fn course_length_ft(course: &[openphotex_sim::mtm2::CourseSegment]) -> f64 {
    use openphotex_sim::mtm2::CourseSegment::*;
    course
        .iter()
        .map(|s| match s {
            Straight(st) => {
                let dx = st.end[0] - st.start[0];
                let dy = st.end[1] - st.start[1];
                let dz = st.end[2] - st.start[2];
                (dx * dx + dy * dy + dz * dz).sqrt()
            }
            Arc(a) => {
                let mut span = (a.exit_angle - a.entry_angle) % (std::f64::consts::PI * 2.0);
                if span > std::f64::consts::PI {
                    span -= std::f64::consts::PI * 2.0;
                }
                if span < -std::f64::consts::PI {
                    span += std::f64::consts::PI * 2.0;
                }
                a.radius * span.abs()
            }
        })
        .sum()
}

pub fn world_speed_ft_s(s: &openphotex_sim::mtm2::Mtm2TruckState) -> f64 {
    let (m, b) = (&s.matrix, &s.bvel);
    let vx = m[0] * b[0] + m[1] * b[1] + m[2] * b[2];
    let vz = m[6] * b[0] + m[7] * b[1] + m[8] * b[2];
    hypot2(vx, vz)
}

/// A built track's init template, reused across tuning trials.
pub struct TrackTemplate {
    pub track: String,
    pub pod: String,
    pub init: SessionInit,
    pub course_ft: f64,
    pub segments: usize,
    pub checkpoints: usize,
    pub build_ms: f64,
}

pub fn build_template(args: &Args, pod: &Path, level: &str) -> Result<TrackTemplate, String> {
    build_template_weather(args, pod, level, args.weather)
}

pub fn build_template_weather(args: &Args, pod: &Path, level: &str, weather: i32) -> Result<TrackTemplate, String> {
    let t0 = std::time::Instant::now();
    let pod_name = pod.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (vfs, _) = mounted_with(&args.install, pod)?;
    let opts = BuildOptions { truck_files: vec![BIGFOOT.into()], ..Default::default() };
    let build = build_track(&vfs, level, &opts).map_err(|e| format!("build: {e}"))?;
    let io = InitOptions { laps: args.laps, weather, autopilot: true, ai_speed: args.ai_speed, ..Default::default() };
    let mut init = session_init(&build, &args.rules, args.difficulty, &io)?;
    if init.trucks.is_empty() {
        return Err("no start grid".into());
    }
    if args.tire_cut.is_some() || args.suspension.is_some() || args.transfer.is_some() {
        let mut setup = serde_json::Map::new();
        if let Some(v) = args.tire_cut { setup.insert("tireCut".into(), serde_json::json!(v)); }
        if let Some(v) = args.suspension { setup.insert("suspension".into(), serde_json::json!(v)); }
        if let Some(v) = args.transfer { setup.insert("transferSetting".into(), serde_json::json!(v)); }
        let setup: omc_sim::init::TruckSetupInit = serde_json::from_value(serde_json::Value::Object(setup)).map_err(|e| format!("setup: {e}"))?;
        for t in init.trucks.iter_mut() {
            t.setup = Some(setup.clone());
        }
    }
    let segments = build.sim.course.len().max(1);
    let checkpoints = init.race.as_ref().map_or(0, |r| r.checkpoints.len()).max(1);
    // The true built course length (arcs included) comes from a Session; build once quickly.
    let mut probe = init.clone();
    if args.single && probe.trucks.len() > 1 {
        probe.trucks.truncate(1);
    }
    let course_ft = Session::new(probe).map(|s| course_length_ft(&s.world.course)).unwrap_or(0.0);
    Ok(TrackTemplate {
        track: track_key(pod, level),
        pod: pod_name,
        init,
        course_ft,
        segments,
        checkpoints,
        build_ms: t0.elapsed().as_secs_f64() * 1000.0,
    })
}

pub struct SimResult {
    pub stats: Vec<TruckRun>,
    pub course_ft: f64,
    pub steps: u64,
    pub sim_ms: f64,
    pub n: usize,
    pub clock: f64,
    pub progress: Vec<f64>,
    pub final_progress: Vec<f64>,
    /// Truck 0: time spent per course segment.
    pub seg_time: Vec<f64>,
    /// Truck 0: incidents counted per segment (missed, heli, stuck, air).
    pub seg_bad: Vec<f64>,
    /// Truck-truck contact episodes with bump/hit classification.
    pub contacts: Vec<TruckContactRecord>,
    pub heli_log: Vec<HeliIncident>,
    pub blocker_probe: Option<BlockerProbe>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct NeuralSample {
    pub x: Vec<f64>,
    /// Normalized target controls: steer / 0.45, target speed / 150 ft/s.
    pub y: [f64; 2],
}

impl NeuralSample {
    pub fn features(&self) -> &[f64] { &self.x }
}

struct Collector<'a> {
    samples: &'a mut Vec<NeuralSample>,
    every: u64,
    max: usize,
    teacher: bool,
    label_policy: Option<&'a omc_sim::neural_driver::NeuralPolicy>,
}

/// Deterministic small RNG for perturbation runs.
#[derive(Clone, Copy)]
pub struct SmallRng(pub u64);
impl SmallRng {
    pub fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 { lo + (hi - lo) * self.next() }
}

pub fn fnv(s: &str) -> u64 {
    let mut h = 1469598103934665603u64;
    for b in s.as_bytes() { h ^= *b as u64; h = h.wrapping_mul(1099511628211); }
    h
}

#[derive(Clone, Copy, Debug)]
pub struct Perturb {
    pub scale: f64,
    pub seed: u64,
    pub every: u64,
}

impl Perturb {
    pub fn for_track(args: &Args, key: &str, extra: u64) -> Option<Perturb> {
        (args.perturb > 0.0).then(|| Perturb {
            scale: args.perturb,
            seed: (args.seed ^ fnv(key) ^ extra.wrapping_mul(0x9e3779b97f4a7c15)).max(1),
            every: 300,
        })
    }
}

fn perturb_init(init: &mut SessionInit, p: Perturb) {
    let mut rng = SmallRng(p.seed ^ 0xa5a5a5a5);
    for t in init.trucks.iter_mut() {
        let h = t.start.heading.unwrap_or(0.0);
        let lateral = rng.range(-1.0, 1.0) * 3.0 * p.scale;
        let forward = rng.range(-1.0, 1.0) * 3.0 * p.scale;
        t.start.pos[0] += h.sin() * forward + h.cos() * lateral;
        t.start.pos[2] += h.cos() * forward - h.sin() * lateral;
        t.start.heading = Some(h + rng.range(-1.0, 1.0) * 0.10 * p.scale);
    }
}

/// Run one built session to finish or timeout, collecting per-truck telemetry.
pub fn simulate(init: SessionInit, max_seconds: f64, stop_after: Option<f64>) -> Result<SimResult, String> {
    simulate_inner(init, max_seconds, stop_after, None, None)
}

pub fn simulate_perturbed(init: SessionInit, max_seconds: f64, stop_after: Option<f64>, perturb: Option<Perturb>) -> Result<SimResult, String> {
    simulate_inner(init, max_seconds, stop_after, None, perturb)
}

/// Run a session with the standard drivers while recording (features, controls) pairs for neural imitation.
pub fn simulate_collect(init: SessionInit, max_seconds: f64, every: u64, max: usize, perturb: Option<Perturb>) -> Result<(SimResult, Vec<NeuralSample>), String> {
    let teacher = init.ai_neural_teacher;
    let mut samples = Vec::new();
    let res = simulate_inner(init, max_seconds, None, Some(Collector { samples: &mut samples, every: every.max(1), max, teacher, label_policy: None }), perturb)?;
    Ok((res, samples))
}

/// Collect (state, label-policy action) pairs while the session's own policy drives (or the label policy drives).
pub fn simulate_collect_policy(init: SessionInit, max_seconds: f64, every: u64, max: usize, perturb: Option<Perturb>, label_policy: &omc_sim::neural_driver::NeuralPolicy) -> Result<(SimResult, Vec<NeuralSample>), String> {
    let mut samples = Vec::new();
    let res = simulate_inner(init, max_seconds, None, Some(Collector { samples: &mut samples, every: every.max(1), max, teacher: false, label_policy: Some(label_policy) }), perturb)?;
    Ok((res, samples))
}

fn simulate_inner(mut init: SessionInit, max_seconds: f64, stop_after: Option<f64>, mut collect: Option<Collector<'_>>, perturb: Option<Perturb>) -> Result<SimResult, String> {
    if let Some(p) = perturb { perturb_init(&mut init, p); }
    let collecting = collect.is_some();
    let mut s = Session::new(init).map_err(|e| format!("session: {e}"))?;
    if collecting { s.set_record_neural_features(true); }
    s.set_record_truck_contacts(true);
    let mut prng = SmallRng(perturb.map_or(1, |p| p.seed ^ 0x5eed5eed));
    if let Some(p) = perturb {
        for t in s.trucks.iter_mut() {
            t.state.bvel[2] += prng.range(-1.0, 1.0) * 12.0 * p.scale;
        }
    }
    let n = s.trucks.len();
    let course_ft = course_length_ft(&s.world.course);
    let nseg = s.world.course.len();
    let n_cp = s.race.as_ref().map_or(1, |r| r.checkpoints.len().max(1));
    let race_laps = s.race.as_ref().map_or(1, |r| r.laps.max(1)) as f64;
    let mut stats: Vec<TruckRun> = vec![TruckRun::default(); n];
    let mut progress = vec![0.0f64; n];
    let mut max_progress = vec![0.0f64; n];
    let mut prev_missed = vec![false; n];
    let mut prev_heli = vec![false; n];
    let mut prev_place: Vec<u32> = vec![0; n];
    let mut have_prev_place = false;
    let mut heli_log: Vec<HeliIncident> = Vec::new();
    let probe_blocker = std::env::var_os("OMC_PROBE_BLOCKER").is_some();
    let probe_hold_s: f64 = std::env::var("OMC_PROBE_BLOCKER_S").ok().and_then(|v| v.parse().ok()).unwrap_or(10.0);
    let probe_hold_pos = s.trucks.first().map(|t| (t.state.pos, t.state.matrix));
    let mut probe_pass_t: Vec<Option<f64>> = vec![None; n];
    let mut probe_queue_s: Vec<f64> = vec![0.0; n];
    let dump_traffic = std::env::var_os("NN_DUMP_TRAFFIC").is_some();
    let mut traffic_rows: Vec<(usize, usize, [f64; 15])> = Vec::new();
    let mut prev_pos: Vec<[f64; 2]> = s.trucks.iter().map(|t| [t.state.pos[0], t.state.pos[2]]).collect();
    let mut seg_time = vec![0.0f64; nseg];
    let mut seg_bad = vec![0.0f64; nseg];
    let mut input = StepInput::default();
    let mut steps = 0u64;
    let mut sim_ms = 0.0;
    let mut clock = 0.0f64;
    // Reservoir sampling keeps a uniform-in-time subset of labels across the full race when
    // `max` is smaller than the number of candidate states (long tracks otherwise only labelled
    // their opening seconds because collection stopped at the cap).
    let mut collect_seen = 0u64;
    let mut collect_rng = SmallRng(0x9e3779b97f4a7c15);
    loop {
        let mut pending: Vec<Option<Vec<f64>>> = Vec::new();
        let mut pending_teacher: Vec<Option<Vec<f64>>> = Vec::new();
        if let Some(col) = collect.as_mut() {
            if let Some(v) = s.race_view() {
                if v.started && (v.clock <= 0.5 || steps % col.every == 0) {
                    pending.reserve(n);
                    pending_teacher.reserve(n);
                    let teacher_line = if std::env::var_os("NN_LABEL_TEACHER_LINE").is_some() {
                        col.label_policy.map(|lp| lp.line_fixed.unwrap_or(lp.hint_arc_offset))
                    } else {
                        None
                    };
                    for i in 0..n {
                        let vt = &v.trucks[i];
                        let t = &s.trucks[i];
                        if !vt.finished && !vt.out_of_race && t.autopilot && t.state.heli_timer <= 0.0 && !t.in_flight() {
                            s.refresh_neural_obstacles(i);
                            let feats = if std::env::var_os("NN_COLLECT_NEUTRAL_FEATURES").is_some() {
                                s.neural_features_neutral(i)
                            } else {
                                s.neural_features(i)
                            };
                            pending.push(Some(feats));
                            pending_teacher.push(teacher_line.map(|off| s.neural_features_with_line_offset(i, off)));
                        } else {
                            pending.push(None);
                            pending_teacher.push(None);
                        }
                    }
                }
            }
        }
        let t0 = std::time::Instant::now();
        s.step(&mut input);
        sim_ms += t0.elapsed().as_secs_f64() * 1000.0;
        steps += 1;
        if let Some(col) = collect.as_mut() {
            for (i, feats) in pending.into_iter().enumerate() {
                let Some(x) = feats else { continue };
                if s.trucks[i].state.heli_timer > 0.0 || s.trucks[i].in_flight() { continue; }
                if col.teacher && !s.neural_teacher_labeled(i) { continue; }
                let y = if let Some(lp) = col.label_policy {
                    let src: &[f64] = pending_teacher.get(i).and_then(|v| v.as_deref())
                        .unwrap_or_else(|| s.last_neural_features(i).unwrap_or(&x));
                    let (st, sp) = lp.controls_for(src);
                    let (_, yaw_damp, _) = lp.active_actuator(src);
                    let rate = src.get(3).copied().unwrap_or(0.0) * 4.0;
                    let st_eff = (st - yaw_damp * rate).clamp(-omc_sim::neural_driver::NEURAL_STEER_LIMIT, omc_sim::neural_driver::NEURAL_STEER_LIMIT);
                    [(st_eff / omc_sim::neural_driver::NEURAL_STEER_LIMIT).clamp(-1.5, 1.5), (sp / 150.0).clamp(0.0, 1.25)]
                } else {
                    s.neural_training_target(i)
                };
                let mut y = y;
                // Optional lookahead-route labels: use the pure-pursuit steering and braking-aware speed features
                // from the extended local-course lookahead block (raw indices 796 = steer, 797 = speed), while
                // keeping the stock driver's speed target as an upper bound.
                if std::env::var_os("NN_LOOKAHEAD_LABEL").is_some() && x.len() >= 806 {
                    let look_sh = x[796].clamp(-1.5, 1.5);
                    let look_sp = x[797].clamp(0.0, 1.25);
                    y[0] = look_sh;
                    if std::env::var_os("NN_LOOKAHEAD_SPEED").is_some() {
                        y[1] = if y[1] > 0.01 { y[1].min(look_sp) } else { look_sp };
                    }
                }
                let sample = NeuralSample { x, y };
                collect_seen += 1;
                if col.samples.len() < col.max {
                    col.samples.push(sample);
                } else if col.max > 0 {
                    let j = (collect_rng.next() * collect_seen as f64) as usize;
                    if j < col.max {
                        col.samples[j] = sample;
                    }
                }
            }
        }
        let Some(view) = s.race_view() else { break };
        clock = view.clock;
        if probe_blocker && view.started && view.clock < probe_hold_s && !s.trucks.is_empty() {
            if let Some((pos, matrix)) = probe_hold_pos {
                let t = &mut s.trucks[0];
                t.state.pos = pos;
                t.state.matrix = matrix;
                t.state.bvel = [0.0; 3];
                t.state.rates = [0.0; 3];
                t.state.controls.throttle = 0.0;
                t.state.controls.brake_front = 1.0;
                t.state.controls.brake_rear = 1.0;
            }
        }
        if view.started {
            if dump_traffic && steps % 6 == 0 {
                for ti in 0..n {
                    let f = s.neural_features(ti);
                    if f.len() >= 790 {
                        let mut row = [0.0f64; 15];
                        row.copy_from_slice(&f[775..790]);
                        traffic_rows.push((steps as usize, ti, row));
                    }
                }
            }
            let dt = s.world.step;
            if probe_blocker && view.clock < probe_hold_s && view.trucks.len() > 1 {
                let blocker_place = view.trucks[0].place;
                for i in 1..view.trucks.len() {
                    if probe_pass_t[i].is_none() && view.trucks[i].place < blocker_place {
                        probe_pass_t[i] = Some(view.clock);
                    }
                }
            }
            let race_snapshot: Vec<(f64, u32, usize)> = s
                .race
                .as_ref()
                .map(|r| r.trucks.iter().map(|rt| (rt.passed as f64 + rt.progress, rt.laps, rt.checkpoint)).collect())
                .unwrap_or_default();
            for i in 0..n {
                let t = &s.trucks[i];
                let v = world_speed_ft_s(&t.state);
                let mph = v * FT_S_TO_MPH;
                let st = &mut stats[i];
                if mph > st.top_mph {
                    st.top_mph = mph;
                }
                let [px, pz] = prev_pos[i];
                st.distance_ft += hypot2(t.state.pos[0] - px, t.state.pos[2] - pz);
                prev_pos[i] = [t.state.pos[0], t.state.pos[2]];
                if let Some(&(p, _laps, _cp)) = race_snapshot.get(i) {
                    let frac = (p / (n_cp as f64 * race_laps)).min(1.0);
                    progress[i] = frac;
                    if frac > max_progress[i] {
                        max_progress[i] = frac;
                    }
                }
                let vt = &view.trucks[i];
                if vt.finished || vt.out_of_race {
                    if vt.finished {
                        max_progress[i] = 1.0;
                    }
                    continue;
                }
                if vt.missed && !prev_missed[i] {
                    st.missed_events += 1;
                    if i == 0 && t.state.ap.segment < nseg {
                        seg_bad[t.state.ap.segment] += 1.0;
                    }
                }
                prev_missed[i] = vt.missed;
                let heli = t.state.heli_timer > 0.0 || t.in_flight();
                if heli && !prev_heli[i] {
                    st.heli_events += 1;
                    heli_log.push(HeliIncident {
                        t: s.sim_time(),
                        truck: i,
                        segment: t.state.ap.segment,
                        missed: vt.missed,
                        speed_mph: mph,
                    });
                    if i == 0 && t.state.ap.segment < nseg {
                        seg_bad[t.state.ap.segment] += 3.0;
                    }
                }
                if heli {
                    st.heli_s += dt;
                }
                prev_heli[i] = heli;
                if v < 5.0 && !heli {
                    st.stuck_s += dt;
                    if i == 0 && t.state.ap.segment < nseg {
                        seg_bad[t.state.ap.segment] += dt * 0.05;
                    }
                }
                if t.state.tires.iter().filter(|w| w.on_ground).count() == 0 {
                    st.air_s += dt;
                }
                if i == 0 && t.state.ap.segment < nseg {
                    seg_time[t.state.ap.segment] += dt;
                }
            }
            // Traffic-flow telemetry: green-flag position gains (overtakes), single-file time, stopped-queue time.
            let cur_place: Vec<u32> = view.trucks.iter().map(|t| t.place).collect();
            if have_prev_place {
                for i in 0..n {
                    let vi = &view.trucks[i];
                    if vi.finished || vi.out_of_race || vi.place == 0 || prev_place[i] == 0 { continue; }
                    if vi.place < prev_place[i] {
                        stats[i].overtakes += prev_place[i] - vi.place;
                    }
                }
            }
            prev_place.copy_from_slice(&cur_place);
            have_prev_place = true;
            let wf = s.world.world_ft;
            let wrap = |d: f64| -> f64 {
                let m = d.rem_euclid(wf);
                if m > 0.5 * wf { m - wf } else { m }
            };
            for i in 0..n {
                let vi = &view.trucks[i];
                if vi.finished || vi.out_of_race || s.trucks[i].state.heli_timer > 0.0 || s.trucks[i].in_flight() { continue; }
                let ti = &s.trucks[i];
                let pi = ti.state.pos;
                let psi = ti.state.euler[2];
                let (sh, ch) = psi.sin_cos();
                let mph = world_speed_ft_s(&ti.state) * FT_S_TO_MPH;
                let mut single = false;
                let mut queue = false;
                for j in 0..n {
                    if i == j { continue; }
                    let vj = &view.trucks[j];
                    if vj.finished || vj.out_of_race || s.trucks[j].state.heli_timer > 0.0 || s.trucks[j].in_flight() { continue; }
                    let pj = s.trucks[j].state.pos;
                    let dx = wrap(pj[0] - pi[0]);
                    let dz = wrap(pj[2] - pi[2]);
                    let lf = dx * sh + dz * ch;
                    let lr = dx * ch - dz * sh;
                    if lf > 4.0 && lf < 35.0 && lr.abs() < 8.0 && mph < 25.0 {
                        single = true;
                    }
                    if lf > 0.0 && lf < 40.0 && lr.abs() < 12.0 && mph < 8.0 {
                        queue = true;
                    }
                }
                if single { stats[i].single_file_s += dt; }
                if queue {
                    stats[i].queue_s += dt;
                    if probe_blocker && view.clock < probe_hold_s { probe_queue_s[i] += dt; }
                }
            }
        }
        if let Some(p) = perturb {
            if view.started && steps % p.every == 0 {
                for (i, t) in s.trucks.iter_mut().enumerate() {
                    if view.trucks.get(i).is_some_and(|v| v.finished || v.out_of_race) { continue; }
                    t.state.bvel[0] += prng.range(-1.0, 1.0) * 5.0 * p.scale;
                    t.state.rates[2] += prng.range(-1.0, 1.0) * 0.18 * p.scale;
                }
            }
        }
        if view.started {
            let all_done = view.trucks.iter().all(|t| t.finished || t.out_of_race);
            if all_done || view.clock >= max_seconds {
                break;
            }
            if let Some(limit) = stop_after {
                if view.clock > limit {
                    break;
                }
            }
        }
        if steps > 60 * 60 * 30 {
            break;
        }
    }
    let Some(view) = s.race_view() else { return Err("no race view".into()) };
    for i in 0..n {
        let vt = &view.trucks[i];
        let st = &mut stats[i];
        st.finished = vt.finished;
        st.race_time = vt.race_time;
        st.best_lap = vt.best;
        st.laps = vt.laps;
        st.final_checkpoint = vt.checkpoint;
        st.final_segment = s.trucks[i].state.ap.segment;
        st.final_speed_mph = world_speed_ft_s(&s.trucks[i].state) * FT_S_TO_MPH;
        st.final_missed = vt.missed;
        st.out_of_race = vt.out_of_race;
        st.rescued = s.trucks[i].rescued;
        st.wraps = s.trucks[i].wraps;
        let time = if vt.finished && vt.best > 0.0 {
            vt.best
        } else if vt.finished && vt.race_time > 0.0 {
            vt.race_time
        } else {
            view.clock
        };
        st.avg_mph = if time > 0.0 && course_ft > 0.0 { (course_ft / time) * FT_S_TO_MPH } else { 0.0 };
        if vt.finished && st.laps > 1 && vt.race_time > 0.0 {
            st.avg_mph = (course_ft * st.laps as f64 / vt.race_time) * FT_S_TO_MPH;
        }
        if vt.finished {
            max_progress[i] = 1.0;
            progress[i] = 1.0;
        }
    }
    if let Ok(path) = std::env::var("NN_DUMP_TRAFFIC") {
        if path != "1" {
            if let Ok(file) = std::fs::File::create(&path) {
                use std::io::Write;
                let mut w = std::io::BufWriter::new(file);
                for (step, ti, row) in &traffic_rows {
                    let _ = write!(w, "{step} {ti}");
                    for v in row { let _ = write!(w, " {v:.6}"); }
                    let _ = writeln!(w);
                }
            }
        }
    }
    let blocker_probe = if probe_blocker && n > 1 {
        let followers = n - 1;
        let times: Vec<f64> = (1..n).filter_map(|i| probe_pass_t[i]).collect();
        let passed = times.len();
        let queues: Vec<f64> = (1..n).map(|i| probe_queue_s[i]).collect();
        Some(BlockerProbe {
            hold_s: probe_hold_s,
            followers,
            passed,
            pass_fraction: passed as f64 / followers as f64,
            mean_pass_s: (!times.is_empty()).then(|| times.iter().sum::<f64>() / times.len() as f64),
            mean_queue_s: queues.iter().sum::<f64>() / followers as f64,
            max_queue_s: queues.iter().copied().fold(0.0, f64::max),
        })
    } else { None };
    let raw_contacts = s.take_truck_contacts();
    let contacts: Vec<TruckContactRecord> = raw_contacts.into_iter().map(|c: TruckContactEvent| {
        let kind = if c.peak_closing_ft_s >= HIT_CLOSING_FT_S { "hit" } else { "bump" };
        TruckContactRecord {
            a: c.a,
            b: c.b,
            start_time: c.start_time,
            end_time: c.end_time,
            duration_s: (c.end_time - c.start_time).max(0.0),
            steps: c.steps,
            peak_closing_ft_s: c.peak_closing_ft_s,
            peak_closing_mph: c.peak_closing_ft_s * FT_S_TO_MPH,
            peak_force: c.peak_force,
            impulse: c.impulse,
            hull: c.hull,
            wheels: c.wheels,
            pos: c.pos,
            kind: kind.into(),
        }
    }).collect();
    for c in &contacts {
        for idx in [c.a, c.b] {
            if let Some(st) = stats.get_mut(idx) {
                st.contacts += 1;
                if c.kind == "hit" { st.hits += 1; } else { st.bumps += 1; }
                st.max_contact_mph = st.max_contact_mph.max(c.peak_closing_mph);
                st.max_contact_force = st.max_contact_force.max(c.peak_force);
            }
        }
    }
    Ok(SimResult {
        stats,
        course_ft,
        steps,
        sim_ms,
        n: n.max(1),
        clock,
        progress: max_progress,
        final_progress: progress,
        seg_time,
        seg_bad,
        contacts,
        heli_log,
        blocker_probe,
    })
}

/// Classify a failed truck from its telemetry.
pub fn classify(t: &TruckRun, finished: bool, course_ft: f64) -> String {
    if finished {
        return String::new();
    }
    if t.final_missed || t.missed_events > 0 {
        if t.stuck_s > 40.0 {
            return "missed + stuck".into();
        }
        if t.heli_events > 0 {
            return "missed + rescue".into();
        }
        return "missed checkpoint".into();
    }
    if t.heli_events > 2 {
        return "repeated rescue (falls/stuck)".into();
    }
    if t.heli_events > 0 {
        return "needed rescue".into();
    }
    if t.stuck_s > 30.0 {
        return "stuck / flipped".into();
    }
    if course_ft > 0.0 && t.distance_ft > course_ft * 1.4 {
        return "bypassed gate / lost".into();
    }
    if t.top_mph < 20.0 {
        return "never started / flipped at start".into();
    }
    "slow / timeout".into()
}

pub fn result_from_sim(tmpl: &TrackTemplate, tuning: &Tuning, args: &Args, sim: std::result::Result<SimResult, String>, wall_ms: f64) -> TrackResult {
    let mut res = TrackResult {
        track: tmpl.track.clone(),
        pod: tmpl.pod.clone(),
        laps: args.laps,
        course_ft: tmpl.course_ft,
        checkpoints: tmpl.checkpoints,
        segments: tmpl.segments,
        ..Default::default()
    };
    match sim {
        Ok(sr) => {
            res.build_ms = tmpl.build_ms;
            res.sim_ms = wall_ms;
            res.steps = sr.steps;
            res.trucks = sr.n;
            res.finished_count = sr.stats.iter().filter(|t| t.finished).count();
            res.bumps = sr.contacts.iter().filter(|c| c.kind == "bump").count() as u32;
            res.hits = sr.contacts.iter().filter(|c| c.kind == "hit").count() as u32;
            res.contacts = sr.contacts;
            res.heli_log = sr.heli_log;
            res.blocker_probe = sr.blocker_probe;
            res.truck = sr.stats.first().cloned().unwrap_or_default();
            res.all = sr.stats;
            res.status = if res.truck.finished { "finished".into() } else { "timeout".into() };
            res.failure = classify(&res.truck, res.truck.finished, res.course_ft);
        }
        Err(e) => {
            res.status = "error".into();
            res.error = Some(e);
            res.failure = "runtime error".into();
        }
    }
    let _ = tuning;
    res
}


fn checkpoint_course_straights(probe: &Session, init: &SessionInit, radius: f64, gate_leg: f64) -> Option<Vec<openphotex_sim::mtm2::SitStraightInput>> {
    use openphotex_sim::mtm2::CourseSegment;
    let race = init.race.as_ref()?;
    if race.checkpoints.len() < 2 { return None; }
    // Sample the original course (x, z, tangent) to give each gate its true passage direction.
    let mut samples: Vec<(f64, f64, f64, f64)> = Vec::new();
    let mut add_sample = |x: f64, y: f64, z: f64, y2: f64, z2: f64, tx: f64, tz: f64| {
        let _ = (y, y2, z2);
        let l = hypot2(tx, tz);
        if l > 1e-9 { samples.push((x, z, tx / l, tz / l)); }
    };
    for seg in &probe.world.course {
        match seg {
            CourseSegment::Straight(st) => {
                let (x0, z0, x1, z1) = (st.start[0], st.start[2], st.end[0], st.end[2]);
                let (tx, tz) = (x1 - x0, z1 - z0);
                let l = hypot2(tx, tz);
                if l < 1e-6 { continue; }
                let n = ((l / 8.0).ceil() as usize).max(1);
                for k in 0..=n {
                    let f = k as f64 / n as f64;
                    add_sample(x0 + tx * f, 0.0, z0 + tz * f, 0.0, 0.0, tx, tz);
                }
            }
            CourseSegment::Arc(a) => {
                let span = crate::wrap_angle_f64(a.exit_angle - a.entry_angle);
                if span.abs() < 1e-6 { continue; }
                let arc_len = a.radius * span.abs();
                let n = ((arc_len / 8.0).ceil() as usize).max(2);
                for k in 0..=n {
                    let f = k as f64 / n as f64;
                    let ang = a.entry_angle + span * f;
                    let x = a.centre[0] + a.radius * ang.sin();
                    let z = a.centre[2] + a.radius * ang.cos();
                    // d/dang (sin, cos) = (cos, -sin), times sign of span.
                    let (tx, tz) = (ang.cos() * span.signum(), -ang.sin() * span.signum());
                    add_sample(x, 0.0, z, 0.0, 0.0, tx, tz);
                }
            }
        }
    }
    if samples.is_empty() { return None; }
    let start = init.trucks.first()?.start.pos;
    let mut pts: Vec<[f64; 3]> = Vec::new();
    pts.push([start[0], start[1], start[2]]);
    let mut gate_vertices: Vec<bool> = vec![false];
    for cp in &race.checkpoints {
        let p = cp.gate.position;
        let mut best = (usize::MAX, f64::INFINITY);
        for (i, sm) in samples.iter().enumerate() {
            let d = hypot2(sm.0 - p[0], sm.1 - p[2]);
            if d < best.1 { best = (i, d); }
        }
        let (dx, dz) = if best.0 < samples.len() { (samples[best.0].2, samples[best.0].3) } else { (0.0, 1.0) };
        // Orient the gate crossing along the original course direction the truck would travel there.
        pts.push([p[0] - dx * gate_leg, p[1], p[2] - dz * gate_leg]);
        gate_vertices.push(true);
        pts.push([p[0] + dx * gate_leg, p[1], p[2] + dz * gate_leg]);
        gate_vertices.push(true);
    }
    pts.push([start[0], start[1], start[2]]);
    gate_vertices.push(false);
    let m = pts.len();
    let legs: Vec<(f64, f64, f64)> = (0..m - 1).map(|i| {
        let (dx, dz) = (pts[i + 1][0] - pts[i][0], pts[i + 1][2] - pts[i][2]);
        let len = hypot2(dx, dz);
        if len > 1e-6 { (dx / len, dz / len, len) } else { (0.0, 0.0, 0.0) }
    }).collect();
    let mut t = vec![0.0f64; m];
    for i in 0..m {
        let (li, ri) = if i == 0 || i == m - 1 { (m - 2, 0) } else { (i - 1, i) };
        let (l1, l2) = (legs[li].2, legs[ri].2);
        if l1 < 1e-6 || l2 < 1e-6 { continue; }
        let (ux, uz) = (legs[li].0, legs[li].1);
        let (vx, vz) = (legs[ri].0, legs[ri].1);
        let cross = (ux * vz - uz * vx).abs();
        let dot = (ux * vx + uz * vz).clamp(-1.0, 1.0);
        let turn = cross.atan2(dot).abs();
        if turn < 0.02 { continue; }
        let max_t = 0.42 * l1.min(l2);
        let cap = if gate_vertices[i] { (gate_leg * 0.62).min(max_t) } else { max_t };
        let want = radius * (turn * 0.5).tan();
        t[i] = want.min(cap);
    }
    let mut out = Vec::new();
    for i in 0..m - 1 {
        let (ux, uz, len) = legs[i];
        if len < 1e-6 { continue; }
        let ts = t[i].min(0.42 * len);
        let te = t[i + 1].min(0.42 * len);
        let a = [pts[i][0] + ux * ts, pts[i][1], pts[i][2] + uz * ts];
        let b = [pts[i + 1][0] - ux * te, pts[i + 1][1], pts[i + 1][2] - uz * te];
        let l = hypot2(b[0] - a[0], b[2] - a[2]);
        if l < 1.0 {
            let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5];
            out.push(openphotex_sim::mtm2::SitStraightInput {
                start_ft: [mid[0] - ux * 0.5, mid[1], mid[2] - uz * 0.5],
                end_ft: [mid[0] + ux * 0.5, mid[1], mid[2] + uz * 0.5],
                ctype: 1, cspeed_type: 0, cdec_point: 30.0, cspeed: 0.0, speed_limit: 0.0, track_width_ft: 32.0,
            });
        } else {
            out.push(openphotex_sim::mtm2::SitStraightInput {
                start_ft: a, end_ft: b,
                ctype: 1, cspeed_type: 0, cdec_point: 30.0, cspeed: 0.0, speed_limit: 0.0, track_width_ft: 32.0,
            });
        }
    }
    if out.is_empty() { None } else { Some(out) }
}
fn wrap_angle_f64(a: f64) -> f64 {
    use std::f64::consts::PI;
    let mut w = a % (2.0 * PI);
    if w > PI { w -= 2.0 * PI; }
    if w < -PI { w += 2.0 * PI; }
    w
}

fn run_track(args: &Args, pod: &Path, level: &str, profiles: &Profiles) -> TrackResult {
    let pod_name = pod.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let key = track_key(pod, level);
    let tmpl = match build_template(args, pod, level) {
        Ok(t) => t,
        Err(e) => {
            return TrackResult {
                track: key,
                pod: pod_name,
                status: "error".into(),
                error: Some(e),
                failure: "load error".into(),
                laps: args.laps,
                ..Default::default()
            }
        }
    };
    let tuning = profiles.profiles.get(&tmpl.track).cloned().unwrap_or_else(|| args.tune.clone());
    let mut init = tmpl.init.clone();
    apply_tuning(&mut init, &tuning);
    let mut policy = if args.nn_lineup.is_some() { None } else { neural_policy_for(args, &tmpl.track) };
    if let Some(pol) = policy.as_mut() {
        if pol.has_setup_selector() || pol.has_pace_selector() || pol.has_line_selector() || pol.has_traffic_scale_selector() {
            let mut probe_init = init.clone();
            if args.single && probe_init.trucks.len() > 1 { probe_init.trucks.truncate(1); }
            if let Ok(probe) = omc_sim::session::Session::new(probe_init) {
                let feats = probe.neural_features(0);
                let dbg = std::env::var_os("NN_DEBUG_PROBE").is_some();
                if pol.has_traffic_scale_selector() {
                    if let Some((sa, sb)) = pol.traffic_style_choice(&feats) {
                        if dbg { eprintln!("NNPROBE {} traffic_scale {} alt {}", key, sa, sb); }
                        pol.traffic_scale_fixed = Some(sa);
                        pol.traffic_alt_scale_fixed = Some(sb);
                    }
                }
                if pol.has_setup_selector() && args.tire_cut.is_none() && args.suspension.is_none() && args.transfer.is_none() {
                    if let Some((transfer, tire_cut, suspension)) = pol.setup_choice(&feats) {
                        if dbg { eprintln!("NNPROBE {} setup {} {} {}", key, transfer, tire_cut, suspension); }
                        let setup: omc_sim::init::TruckSetupInit = serde_json::from_value(serde_json::json!({
                            "transferSetting": transfer, "tireCut": tire_cut, "suspension": suspension
                        })).expect("setup");
                        for t in init.trucks.iter_mut() { t.setup = Some(setup.clone()); }
                    }
                }
                if pol.has_pace_selector() {
                    if let Some(b) = pol.pace_choice(&feats) {
                        if dbg { eprintln!("NNPROBE {} pace {}", key, b); }
                        pol.pace_fixed = Some(b);
                    }
                }
                if pol.has_line_selector() {
                    if let Some(b) = pol.line_choice(&feats) {
                        if dbg { eprintln!("NNPROBE {} line {}", key, b); }
                        pol.line_fixed = Some(b);
                    }
                }
            }
        }
    }
    if let Some(radius) = std::env::var("NN_CP_COURSE").ok().and_then(|v| v.parse::<f64>().ok()) {
        if let Ok(probe) = Session::new(init.clone()) {
            let leg = std::env::var("NN_CP_LEG").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(100.0);
            if let Some(st) = checkpoint_course_straights(&probe, &init, radius, leg) {
                init.course = Some(st);
            }
        }
    }
    if args.single && init.trucks.len() > 1 {
        init.trucks.truncate(1);
    }
    if args.n_trucks > 0 && init.trucks.len() > args.n_trucks {
        init.trucks.truncate(args.n_trucks);
    }
    let mut lineup_labels: Vec<String> = Vec::new();
    if args.nn_lineup.is_some() {
        match apply_lineup(args, &tmpl.track, &mut init) {
            Ok(labels) => lineup_labels = labels,
            Err(e) => {
                return TrackResult {
                    track: key,
                    pod: pod_name,
                    status: "error".into(),
                    error: Some(e.clone()),
                    failure: "lineup error".into(),
                    laps: args.laps,
                    ..Default::default()
                }
            }
        }
    } else {
        init.ai_neural = policy;
        if let Some(mode) = args.nn_mask.as_deref() {
            let n = init.trucks.len();
            let mask: Vec<bool> = (0..n).map(|i| match mode {
                "player" => i == 0,
                "cpu" => i != 0,
                "both" => true,
                _ => true,
            }).collect();
            init.ai_neural_mask = Some(mask);
        }
    }
    if std::env::var_os("NN_CENTER_GRID").is_some() && init.trucks.len() > 1 {
        if let Ok(probe) = omc_sim::session::Session::new(init.clone()) {
            let base = init.trucks[0].start.pos;
            let heading = init.trucks[0].start.heading.unwrap_or(0.0);
            let (sh, ch) = heading.sin_cos();
            let wf = probe.world.world_ft;
            let base_ground = probe.world.ap_height(base[0].rem_euclid(wf), base[2].rem_euclid(wf));
            let ride = (base[1] - base_ground).max(4.0);
            for i in 0..init.trucks.len() {
                let back = 26.0 * i as f64;
                let x = base[0] - sh * back;
                let z = base[2] - ch * back;
                let h = probe.world.ap_height(x.rem_euclid(wf), z.rem_euclid(wf));
                let st = &mut init.trucks[i].start;
                st.pos = [x, h + ride, z];
                st.heading = Some(heading);
            }
        }
    }
    let t_sim = std::time::Instant::now();
    let sim = simulate_perturbed(init, args.max_seconds, None, Perturb::for_track(args, &tmpl.track, 0));
    let wall_ms = t_sim.elapsed().as_secs_f64() * 1000.0;
    let mut res = result_from_sim(&tmpl, &tuning, args, sim, wall_ms);
    if !lineup_labels.is_empty() {
        for (i, t) in res.all.iter_mut().enumerate() {
            t.policy = lineup_labels.get(i).cloned().unwrap_or_else(|| "stock".into());
        }
    } else {
        let nn_label = args.nn.as_ref().and_then(|p| p.file_stem()).and_then(|s| s.to_str()).unwrap_or("nn").to_string();
        let base_label = if args.profiles.is_some() { "tuned" } else { "stock" }.to_string();
        for (i, t) in res.all.iter_mut().enumerate() {
            let neural = if args.nn.is_none() {
                false
            } else {
                match args.nn_mask.as_deref() {
                    Some("player") => i == 0,
                    Some("cpu") => i != 0,
                    Some("both") | None => true,
                    _ => true,
                }
            };
            t.policy = if neural { nn_label.clone() } else { base_label.clone() };
        }
    }
    res.truck = res.all.first().cloned().unwrap_or_default();
    res
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

fn median(v: &[f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = s.len();
    if n % 2 == 1 { s[n / 2] } else { (s[n / 2 - 1] + s[n / 2]) / 2.0 }
}

pub fn summarize(meta: RunMeta, results: Vec<TrackResult>) -> RunFile {
    let finished: Vec<f64> = results.iter().filter(|r| r.status == "finished").map(|r| r.truck.avg_mph).filter(|x| *x > 0.0).collect();
    let n = results.len();
    let fin = results.iter().filter(|r| r.status == "finished").count();
    let all_frac = mean(&results.iter().map(|r| if r.trucks > 0 { r.finished_count as f64 / r.trucks as f64 } else { 0.0 }).collect::<Vec<_>>());
    let all_trucks_finished = results.iter().filter(|r| r.trucks > 0 && r.finished_count == r.trucks).count();
    let total_trucks: usize = results.iter().map(|r| r.trucks).sum();
    let total_finished: usize = results.iter().map(|r| r.finished_count).sum();
    let truck_mph: Vec<f64> = results.iter().flat_map(|r| r.all.iter()).filter(|t| t.finished && t.avg_mph > 0.0).map(|t| t.avg_mph).collect();
    let finish_t0: Vec<f64> = results.iter().filter(|r| r.status == "finished").map(|r| r.truck.race_time).filter(|x| *x > 0.0).collect();
    let finish_all: Vec<f64> = results.iter().flat_map(|r| r.all.iter()).filter(|t| t.finished && t.race_time > 0.0).map(|t| t.race_time).collect();
    let wins = results.iter().filter(|r| {
        if r.status != "finished" || r.truck.race_time <= 0.0 { return false; }
        let best = r.all.iter().filter(|t| t.finished && t.race_time > 0.0).map(|t| t.race_time).fold(f64::INFINITY, f64::min);
        r.truck.race_time <= best + 1e-9
    }).count();
    let field_best: Vec<f64> = results.iter().filter_map(|r| {
        r.all.iter().filter(|t| t.finished && t.race_time > 0.0).map(|t| t.race_time).fold(None::<f64>, |m, t| Some(m.map_or(t, |x| x.min(t))))
    }).collect();
    let field_worst: Vec<f64> = results.iter().filter_map(|r| {
        r.all.iter().filter(|t| t.finished && t.race_time > 0.0).map(|t| t.race_time).fold(None::<f64>, |m, t| Some(m.map_or(t, |x| x.max(t))))
    }).collect();
    RunFile {
        meta,
        completion_rate: if n > 0 { fin as f64 / n as f64 } else { 0.0 },
        mean_mph: mean(&finished),
        median_mph: median(&finished),
        finished: fin,
        results,
        all_finished_avg: all_frac,
        all_trucks_finished,
        truck_completion_rate: if total_trucks > 0 { total_finished as f64 / total_trucks as f64 } else { 0.0 },
        truck_mean_mph: mean(&truck_mph),
        mean_finish_s: mean(&finish_t0),
        median_finish_s: median(&finish_t0),
        truck_mean_finish_s: mean(&finish_all),
        truck_median_finish_s: median(&finish_all),
        wins,
        field_best_finish_s: mean(&field_best),
        field_worst_finish_s: mean(&field_worst),
    }
}

pub fn now_stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    secs.to_string()
}

pub fn selected_jobs(args: &Args) -> Vec<(PathBuf, String, String)> {
    let mut jobs = Vec::new();
    for pod in pods_in(&args.tracks) {
        let name = pod.file_name().unwrap().to_string_lossy().into_owned();
        let key_stem = name.trim_end_matches(".pod").trim_end_matches(".POD");
        if !only_matches(key_stem, &args.only) && !only_matches(&name, &args.only) {
            continue;
        }
        let Ok(m) = mount_file(&pod, &name) else { continue };
        let levels = levels_of(&m.archive.entries);
        for l in levels {
            let key = track_key(&pod, &l);
            if only_matches(&key, &args.only) {
                jobs.push((pod.clone(), l, key));
            }
        }
    }
    jobs
}

fn write_history(path: Option<&Path>, out: &RunFile) {
    let Some(h) = path else { return };
    // Only whole-track-set runs go in the progression history, not one-track experiments.
    if out.results.len() < 50 {
        return;
    }
    if let Some(parent) = h.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(h) {
        let line = serde_json::json!({
            "label": out.meta.label, "timestamp": out.meta.timestamp, "rules": out.meta.rules,
            "difficulty": out.meta.difficulty, "ai_speed": out.meta.ai_speed, "laps": out.meta.laps,
            "tuning": out.meta.tuning, "completion_rate": out.completion_rate, "mean_mph": out.mean_mph,
            "median_mph": out.median_mph, "finished": out.finished, "total": out.results.len(),
        });
        let _ = writeln!(f, "{}", line);
    }
}

/// Build one track and return its session (used by trace).
fn open_session(args: &Args, pod: &Path, level: &str) -> Result<(Session, f64), String> {
    let tmpl = build_template(args, pod, level)?;
    let tuning = args
        .profiles
        .as_ref()
        .map(|p| load_profiles(p))
        .and_then(|p| p.profiles.get(&tmpl.track).cloned())
        .unwrap_or_else(|| args.tune.clone());
    let mut init = tmpl.init;
    apply_tuning(&mut init, &tuning);
    let mut policy = neural_policy_for(args, &tmpl.track);
    if let Some(pol) = policy.as_mut() {
        if pol.has_setup_selector() || pol.has_pace_selector() || pol.has_line_selector() || pol.has_traffic_scale_selector() {
            let mut probe_init = init.clone();
            if args.single || args.n_trucks == 1 { probe_init.trucks.truncate(1); }
            if args.n_trucks > 0 && probe_init.trucks.len() > args.n_trucks { probe_init.trucks.truncate(args.n_trucks); }
            if let Ok(probe) = omc_sim::session::Session::new(probe_init) {
                let feats = probe.neural_features(0);
                if pol.has_traffic_scale_selector() {
                    if let Some((sa, sb)) = pol.traffic_style_choice(&feats) {
                        pol.traffic_scale_fixed = Some(sa);
                        pol.traffic_alt_scale_fixed = Some(sb);
                    }
                }
                if pol.has_setup_selector() && args.tire_cut.is_none() && args.suspension.is_none() && args.transfer.is_none() {
                    if let Some((transfer, tire_cut, suspension)) = pol.setup_choice(&feats) {
                        let setup: omc_sim::init::TruckSetupInit = serde_json::from_value(serde_json::json!({
                            "transferSetting": transfer, "tireCut": tire_cut, "suspension": suspension
                        })).expect("setup");
                        for t in init.trucks.iter_mut() { t.setup = Some(setup.clone()); }
                    }
                }
                if pol.has_pace_selector() {
                    if let Some(b) = pol.pace_choice(&feats) { pol.pace_fixed = Some(b); }
                }
                if pol.has_line_selector() {
                    if let Some(b) = pol.line_choice(&feats) { pol.line_fixed = Some(b); }
                }
            }
        }
    }
    if let Some(radius) = std::env::var("NN_CP_COURSE").ok().and_then(|v| v.parse::<f64>().ok()) {
        if let Ok(probe) = Session::new(init.clone()) {
            let leg = std::env::var("NN_CP_LEG").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(100.0);
            if let Some(st) = checkpoint_course_straights(&probe, &init, radius, leg) { init.course = Some(st); }
        }
    }
    init.ai_neural = policy;
    if args.single && init.trucks.len() > 1 { init.trucks.truncate(1); }
    if args.n_trucks > 0 && init.trucks.len() > args.n_trucks { init.trucks.truncate(args.n_trucks); }
    if let Some(mode) = args.nn_mask.as_deref() {
        let n = init.trucks.len();
        let mask: Vec<bool> = (0..n).map(|i| match mode { "player" => i == 0, "cpu" => i != 0, _ => true }).collect();
        init.ai_neural_mask = Some(mask);
    }
    if std::env::var_os("NN_CENTER_GRID").is_some() && init.trucks.len() > 1 {
        if let Ok(probe) = Session::new(init.clone()) {
            let base = init.trucks[0].start.pos;
            let heading = init.trucks[0].start.heading.unwrap_or(0.0);
            let (sh, ch) = heading.sin_cos();
            let wf = probe.world.world_ft;
            let base_ground = probe.world.ap_height(base[0].rem_euclid(wf), base[2].rem_euclid(wf));
            let ride = (base[1] - base_ground).max(4.0);
            for i in 0..init.trucks.len() {
                let back = 26.0 * i as f64;
                let x = base[0] - sh * back;
                let z = base[2] - ch * back;
                let h = probe.world.ap_height(x.rem_euclid(wf), z.rem_euclid(wf));
                let st = &mut init.trucks[i].start;
                st.pos = [x, h + ride, z];
                st.heading = Some(heading);
            }
        }
    }
    let s = Session::new(init).map_err(|e| format!("session: {e}"))?;
    let len = course_length_ft(&s.world.course);
    Ok((s, len))
}

fn first_matching_pod(args: &Args) -> (PathBuf, String, String) {
    let only = args.only.clone().unwrap_or_else(|| panic!("needs --only <pod substring>"));
    let sub = only.split(',').next().unwrap_or("").trim().to_lowercase();
    let pod = pods_in(&args.tracks)
        .into_iter()
        .find(|p| p.file_name().unwrap().to_string_lossy().to_lowercase().contains(&sub))
        .expect("a matching pod");
    let name = pod.file_name().unwrap().to_string_lossy().into_owned();
    let m = mount_file(&pod, &name).expect("pod");
    let level = levels_of(&m.archive.entries).into_iter().next().expect("a level");
    (pod, level, name)
}

fn trace_track(args: &Args) {
    let (pod, level, name) = first_matching_pod(args);
    let (mut s, len) = open_session(args, &pod, &level).expect("session");
    let truck = args.truck.min(s.trucks.len().saturating_sub(1));
    let n_cp = s.race.as_ref().map_or(0, |r| r.checkpoints.len());
    eprintln!("trace {} {} len={:.0}ft trucks={} checkpoints={} truck={}", name, level, len, s.trucks.len(), n_cp, truck);
    let mut input = StepInput::default();
    let mut prev_seg = usize::MAX;
    let mut prev_cp = usize::MAX;
    let mut prev_missed = false;
    let mut prev_heli = false;
    let mut next_print = 0.0f64;
    loop {
        s.step(&mut input);
        let Some(view) = s.race_view() else { break };
        let t = &s.trucks[truck];
        let vt = &view.trucks[truck];
        let st = &t.state;
        let mph = world_speed_ft_s(st) * FT_S_TO_MPH;
        let heading = omc_sim::cpu_pace::segment_heading(s.world.course.get(st.ap.segment), &st.pos);
        let herr = heading.map(|h| omc_sim::cpu_pace::wrap_pi(h - st.euler[2]) * 180.0 / std::f64::consts::PI).unwrap_or(0.0);
        let heli = st.heli_timer > 0.0 || t.in_flight();
        if std::env::var_os("NN_DUMP").is_some() && view.started {
            eprintln!("D {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6}", view.clock, st.pos[0], st.pos[1], st.pos[2], st.bvel[0], st.bvel[1], st.bvel[2], st.euler[0], st.euler[1], st.euler[2], mph);
        }
        if view.started && (vt.missed != prev_missed || heli != prev_heli || vt.checkpoint != prev_cp || st.ap.segment != prev_seg) {
            if vt.missed != prev_missed || heli != prev_heli || vt.checkpoint != prev_cp {
                eprintln!(
                    "  * t={:6.1} seg={:3} cp={:2} missed={} heli={} pos=({:.0},{:.0},{:.0}) v={:.1}mph",
                    view.clock, st.ap.segment, vt.checkpoint + 1, vt.missed, heli, st.pos[0], st.pos[1], st.pos[2], mph
                );
            }
            prev_seg = st.ap.segment;
            prev_cp = vt.checkpoint;
            prev_missed = vt.missed;
            prev_heli = heli;
        }
        if view.started && view.clock >= next_print {
            next_print += args.trace_every;
            let c = &st.controls;
            let (cpdist, cptxt) = s.race.as_ref().and_then(|r| r.checkpoints.get(vt.checkpoint)).map_or((0.0, String::new()), |cp| {
                let dx = cp.gate.pos[0] - st.pos[0];
                let dz = cp.gate.pos[2] - st.pos[2];
                (hypot2(dx, dz), format!(" cp@({:.0},{:.0})", cp.gate.pos[0], cp.gate.pos[2]))
            });
            eprintln!(
                "t={:6.1} seg={:3} cp={:2}{} cpdist={:5.0} pos=({:5.0},{:5.0},{:5.0}) v={:5.1} tgt={:5.1} mph | herr={:6.1} xt={:6.1} | steer={:+.2} thr={:.2} brk={:.2}/{:.2} gear={:2} | down={} h={:5.1} place={} laps={} fin={} heli={}",
                view.clock, st.ap.segment, vt.checkpoint + 1, cptxt, cpdist, st.pos[0], st.pos[1], st.pos[2], mph, st.ap.target * FT_S_TO_MPH,
                herr, st.ap.cross_track, c.steer, c.throttle, c.brake_front, c.brake_rear, c.gear,
                st.tires.iter().filter(|w| w.on_ground).count(), st.pos[1], vt.place, vt.laps, vt.finished, heli
            );
        }
        if view.started && (vt.finished || view.clock >= args.max_seconds) {
            eprintln!("END t={:.1} finished={} cp={} laps={} pos=({:.0},{:.0},{:.0}) v={:.1}mph", view.clock, vt.finished, vt.checkpoint + 1, vt.laps, st.pos[0], st.pos[1], st.pos[2], mph);
            break;
        }
        if view.clock >= args.max_seconds + 5.0 {
            break;
        }
    }
}

fn export_track(args: &Args) {
    let (pod, level, name) = first_matching_pod(args);
    let tmpl = build_template(args, &pod, &level).expect("build");
    let tuning = args
        .profiles
        .as_ref()
        .map(|p| load_profiles(p))
        .and_then(|p| p.profiles.get(&tmpl.track).cloned())
        .unwrap_or_else(|| args.tune.clone());
    let mut init = tmpl.init.clone();
    apply_tuning(&mut init, &tuning);
    init.ai_neural = neural_policy_for(args, &tmpl.track);
    if args.single && init.trucks.len() > 1 {
        init.trucks.truncate(1);
    }
    let mut s = Session::new(init).map_err(|e| format!("session: {e}")).expect("session");
    if let Ok(dir) = std::env::var("NN_HEIGHTS_DIR") {
        let step = std::env::var("NN_HEIGHTS_STEP").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(8.0);
        let wf = s.world.world_ft;
        let n = (wf / step).round() as usize;
        let mut bytes = Vec::with_capacity(n * n * 4);
        for iz in 0..n {
            for ix in 0..n {
                let h = s.world.ap_height(ix as f64 * step, iz as f64 * step) as f32;
                bytes.extend_from_slice(&h.to_le_bytes());
            }
        }
        let stem = tmpl.track.split('/').next().unwrap_or("track");
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(format!("{dir}/{stem}.bin"), &bytes).expect("write heights");
        std::fs::write(format!("{dir}/{stem}.meta"), format!("{wf} {step} {n}")).expect("write meta");
    }
    if let Ok(spec) = std::env::var("NN_PROBE") {
        let v: Vec<f64> = spec.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        if v.len() >= 2 {
            let (cx, cz) = (v[0], v[1]);
            let step = v.get(2).copied().unwrap_or(2.0);
            let n = v.get(3).copied().unwrap_or(10.0) as i32;
            for iz in -n..=n {
                let mut row = String::new();
                for ix in -n..=n {
                    let x = cx + ix as f64 * step;
                    let z = cz + iz as f64 * step;
                    row.push_str(&format!("{:5.1} ", s.world.ground.height(x, z)));
                }
                eprintln!("H z={:7.1} {}", cz + iz as f64 * step, row);
            }
        }
    }
    let mut input = StepInput::default();
    let mut traj = Vec::new();
    let mut events = Vec::new();
    let mut next_t = 0.0f64;
    let mut prev_seg = usize::MAX;
    let mut prev_cp = usize::MAX;
    let mut prev_missed = false;
    let mut prev_heli = false;
    let truck = args.truck.min(s.trucks.len().saturating_sub(1));
    loop {
        s.step(&mut input);
        let Some(view) = s.race_view() else { break };
        let st = &s.trucks[truck].state;
        let vt = &view.trucks[truck];
        let mph = world_speed_ft_s(st) * FT_S_TO_MPH;
        let heli = st.heli_timer > 0.0 || s.trucks[truck].in_flight();
        if view.started && (vt.missed != prev_missed || heli != prev_heli || vt.checkpoint != prev_cp || st.ap.segment != prev_seg) {
            if vt.missed != prev_missed || heli != prev_heli || vt.checkpoint != prev_cp {
                events.push(serde_json::json!({
                    "t": view.clock, "seg": st.ap.segment, "cp": vt.checkpoint, "missed": vt.missed, "heli": heli,
                    "pos": st.pos, "mph": mph
                }));
            }
            prev_seg = st.ap.segment;
            prev_cp = vt.checkpoint;
            prev_missed = vt.missed;
            prev_heli = heli;
        }
        if view.started && view.clock >= next_t {
            next_t += 0.1;
            traj.push(serde_json::json!({
                "t": view.clock, "pos": st.pos, "mph": mph, "seg": st.ap.segment, "cp": vt.checkpoint,
                "missed": vt.missed, "heli": heli, "finished": vt.finished
            }));
        }
        if view.started && (vt.finished || view.clock >= args.max_seconds) {
            break;
        }
        if view.clock >= args.max_seconds + 5.0 {
            break;
        }
    }
    if let Ok(spec) = std::env::var("NN_PROBE_END") {
        let v: Vec<f64> = spec.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        if v.len() >= 2 {
            eprintln!("END PROBE boxes near ({}, {}) at t={:.1}:", v[0], v[1], next_t);
            for (i, b) in s.level_boxes.iter().enumerate() {
                if hypot2(b.pos[0] - v[0], b.pos[2] - v[1]) < 60.0 {
                    eprintln!("  box {i} pos={:?} half={:?} vel={:?} mass={} dyn={} bt={} ghost={}", b.pos, b.half, b.vel, b.mass, b.dynamic, b.box_type, tmpl.init.boxes.get(i).map_or(false, |x| x.ghost));
                }
            }
        }
    }
    let course: Vec<serde_json::Value> = s
        .world
        .course
        .iter()
        .enumerate()
        .map(|(i, seg)| match seg {
            openphotex_sim::mtm2::CourseSegment::Straight(st) => serde_json::json!({
                "i": i, "kind": "straight", "start": st.start, "end": st.end, "speed": st.speed, "width": st.track_width
            }),
            openphotex_sim::mtm2::CourseSegment::Arc(a) => serde_json::json!({
                "i": i, "kind": "arc", "centre": a.centre, "radius": a.radius, "entry": a.entry_angle, "exit": a.exit_angle, "speed": a.speed
            }),
        })
        .collect();
    let checkpoints: Vec<serde_json::Value> = s
        .race
        .as_ref()
        .map(|r| {
            r.checkpoints
                .iter()
                .enumerate()
                .map(|(i, cp)| {
                    serde_json::json!({
                        "i": i,
                        "gate_pos": cp.gate.pos, "gate_half": cp.gate.half, "psi": cp.psi,
                        "det_pos": cp.detector.pos, "det_half": cp.detector.half,
                        "center": [cp.gate.pos[0], cp.gate.pos[2]], "half": [cp.gate.half[0], cp.gate.half[2]],
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let boxes: Vec<serde_json::Value> = s
        .level_boxes
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let ib = &tmpl.init.boxes.get(i);
            serde_json::json!({
                "i": i, "pos": b.pos, "half": b.half, "matrix": b.matrix, "box_type": b.box_type, "mass": b.mass,
                "dynamic": b.dynamic, "model": ib.and_then(|x| x.model_name.clone()),
                "ghost": ib.map_or(false, |x| x.ghost), "priority": ib.and_then(|x| x.src.priority),
            })
        })
        .collect();
    let walls: Vec<serde_json::Value> = tmpl.init.walls.iter().flatten().map(|w| {
        serde_json::json!({"pos": w.pos, "size": w.size, "psi": w.psi, "tree": w.tree.is_some()})
    }).collect();
    let ramps: Vec<serde_json::Value> = tmpl.init.ramps.iter().filter_map(|r| {
        let p = r.src.position_ft?;
        Some(serde_json::json!({"pos": p, "size": r.src.size_ft, "theta": r.src.theta, "phi": r.src.phi, "psi": r.src.psi, "mass": r.src.mass}))
    }).collect();
    let out = serde_json::json!({
        "track": tmpl.track, "level": name, "course": course, "checkpoints": checkpoints, "boxes": boxes, "ramps": ramps, "walls": walls,
        "trajectory": traj, "events": events, "trucks": s.trucks.len(), "truck": truck,
        "course_ft": tmpl.course_ft, "result": { "status": if traj.last().and_then(|p| p["finished"].as_bool()).unwrap_or(false) { "finished" } else { "timeout" } }
    });
    if let Some(parent) = args.out.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&args.out, serde_json::to_string_pretty(&out).unwrap()).expect("write export");
    eprintln!("export: {} ({} course segs, {} boxes, {} traj points) -> {}", tmpl.track, course.len(), boxes.len(), traj.len(), args.out.display());
    let _ = level;
}

fn inspect_track(args: &Args) {
    let (pod, level, name) = first_matching_pod(args);
    let tmpl = build_template(args, &pod, &level).expect("build");
    let mut init = tmpl.init.clone();
    apply_tuning(&mut init, &args.tune);
    if args.single && init.trucks.len() > 1 {
        init.trucks.truncate(1);
    }
    let s = Session::new(init).expect("session");
    let len = course_length_ft(&s.world.course);
    if let Some(seg) = s.world.course.get(args.truck) {
        let p = match seg {
            openphotex_sim::mtm2::CourseSegment::Straight(st) => st.start,
            openphotex_sim::mtm2::CourseSegment::Arc(a) => [a.centre[0] + a.entry_angle.sin() * a.radius, a.centre[1], a.centre[2] + a.entry_angle.cos() * a.radius],
        };
        for (i, b) in tmpl.init.boxes.iter().enumerate() {
            if hypot2(b.src.position_ft.unwrap_or([0.0; 3])[0] - p[0], b.src.position_ft.unwrap_or([0.0; 3])[2] - p[2]) < 500.0 {
                println!("  sitbox {i:4} pos={:?} model={:?}", b.src.position_ft, b.model_name);
            }
        }
    }
    println!("{} {} len={:.0}ft trucks={} segments={}", name, level, len, s.trucks.len(), s.world.course.len());
    for (i, seg) in s.world.course.iter().enumerate() {
        match seg {
            openphotex_sim::mtm2::CourseSegment::Straight(st) => {
                let l = ((st.end[0] - st.start[0]).powi(2) + (st.end[2] - st.start[2]).powi(2)).sqrt();
                let mut max_step = 0.0f64;
                let mut max_at = (0.0, 0.0);
                let mut prev_h = s.world.ground.height(st.start[0], st.start[2]);
                let steps = (l / 10.0).ceil().max(1.0) as usize;
                for k in 1..=steps {
                    let u = k as f64 / steps as f64;
                    let (x, z) = (st.start[0] + (st.end[0] - st.start[0]) * u, st.start[2] + (st.end[2] - st.start[2]) * u);
                    let h = s.world.ground.height(x, z);
                    if (h - prev_h).abs() / (l / steps as f64) > max_step {
                        max_step = (h - prev_h).abs() / (l / steps as f64);
                        max_at = (x, z);
                    }
                    prev_h = h;
                }
                println!("seg {i:3} STR {:6.0}ft speed={:5.1}mph width={:.0} dec={:.0} start=({:.0},{:.0}) end=({:.0},{:.0}) maxslope={:.2}@{:.0},{:.0}", l, st.speed * FT_S_TO_MPH, st.track_width, st.dec_point, st.start[0], st.start[2], st.end[0], st.end[2], max_step, max_at.0, max_at.1);
                if args.truck == i && l > 10.0 {
                    let mut htxt = String::new();
                    for k in 0..=8 {
                        let u = k as f64 / 8.0;
                        let (x, z) = (st.start[0] + (st.end[0] - st.start[0]) * u, st.start[2] + (st.end[2] - st.start[2]) * u);
                        htxt.push_str(&format!(" {:.0}ft:{:.0}", u * l, s.world.ground.height(x, z)));
                    }
                    println!("   heights along seg {i}:{htxt}");
                }
            }
            openphotex_sim::mtm2::CourseSegment::Arc(a) => {
                println!("seg {i:3} ARC r={:5.1} speed={:5.1}mph centre=({:.0},{:.0}) bank={:.2}", a.radius, a.speed * FT_S_TO_MPH, a.centre[0], a.centre[2], a.bank);
            }
        }
    }
    if let Some(seg) = s.world.course.get(args.truck) {
        let p = match seg {
            openphotex_sim::mtm2::CourseSegment::Straight(st) => st.start,
            openphotex_sim::mtm2::CourseSegment::Arc(a) => [a.centre[0] + a.entry_angle.sin() * a.radius, a.centre[1], a.centre[2] + a.entry_angle.cos() * a.radius],
        };
        println!("boxes near seg {} start ({:.0},{:.0},{:.0}):", args.truck, p[0], p[1], p[2]);
        for (k, b) in s.level_boxes.iter().enumerate() {
            let d = hypot2(b.pos[0] - p[0], b.pos[2] - p[2]);
            if d < 160.0 {
                println!("  box {:4} type={} mass={:.0} d={:5.0} pos=({:.0},{:.0},{:.0}) half=({:.1},{:.1},{:.1}) dynamic={} x_axis=({:.2},{:.2}) z_axis=({:.2},{:.2})", k, b.box_type, b.mass, d, b.pos[0], b.pos[1], b.pos[2], b.half[0], b.half[1], b.half[2], b.dynamic, b.matrix[0], b.matrix[2], b.matrix[6], b.matrix[8]);
            }
        }
    }
    if let Some(race) = &s.race {
        for (i, cp) in race.checkpoints.iter().enumerate() {
            let p = cp.gate.pos;
            let mut best = (f64::INFINITY, 0usize, 0.0);
            for (k, seg) in s.world.course.iter().enumerate() {
                if let Some(sp) = omc_sim::heli_flight::spot_on_segment(seg, &p) {
                    if sp.u > 0.0001 && sp.u < 0.9999 && sp.distance < best.0 {
                        best = (sp.distance, k, sp.u);
                    }
                }
            }
            let mut best_line = (f64::INFINITY, 0usize);
            for (k, seg) in s.world.course.iter().enumerate() {
                if let Some(sp) = omc_sim::heli_flight::spot_on_segment(seg, &p) {
                    if sp.distance < best_line.0 {
                        best_line = (sp.distance, k);
                    }
                }
            }
            println!(
                "cp {:2} pos=({:6.0},{:5.0},{:6.0}) size=({:.0},{:.0},{:.0}) psi={:5.1}deg nearest_seg={:3} dist={:6.1}ft (interior seg={:3} dist={:6.1}ft) det=({:5.0},{:5.0},{:5.0})",
                i + 1, p[0], p[1], p[2], cp.gate.half[0] * 2.0, cp.gate.half[1] * 2.0, cp.gate.half[2] * 2.0,
                cp.psi.to_degrees(), best_line.1, best_line.0, best.1, best.0,
                cp.detector.half[0] * 2.0, cp.detector.half[1] * 2.0, cp.detector.half[2] * 2.0
            );
        }
    }
}

fn main() {
    let args = parse_args();
    match args.cmd.as_str() {
        "inspect" => inspect_track(&args),
        "export" => export_track(&args),
        "trace" => trace_track(&args),
        "list" => {
            for pod in pods_in(&args.tracks) {
                let name = pod.file_name().unwrap().to_string_lossy().into_owned();
                match mount_file(&pod, &name) {
                    Ok(m) => println!("{name}: {}", levels_of(&m.archive.entries).join(", ")),
                    Err(e) => println!("{name}: ERROR {e}"),
                }
            }
        }
        "signatures" => {
            let jobs = selected_jobs(&args);
            let mut out = serde_json::Map::new();
            for (pod, level, key) in jobs {
                if let Ok(tmpl) = build_template(&args, &pod, &level) {
                    let mut init = tmpl.init.clone();
                    if args.single && init.trucks.len() > 1 { init.trucks.truncate(1); }
                    if let Ok(s) = omc_sim::session::Session::new(init) {
                        let feats = s.neural_features(0);
                        let sig = if feats.len() >= 32 { feats[feats.len()-32..].to_vec() } else { vec![0.0; 32] };
                        out.insert(key.clone(), serde_json::json!(sig));
                    }
                }
            }
            println!("{}", serde_json::to_string(&out).unwrap());
        }
        "run" => {
            let profiles = args.profiles.as_ref().map(|p| load_profiles(p)).unwrap_or_default();
            let jobs = selected_jobs(&args);
            let workers = if args.workers > 0 { args.workers } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) };
            let pool = rayon::ThreadPoolBuilder::new().num_threads(workers).build().expect("thread pool");
            let done = AtomicUsize::new(0);
            let total = jobs.len();
            eprintln!("ai-lab: {} levels on {} workers ({} profiles)", total, workers, profiles.profiles.len());
            let mut results: Vec<TrackResult> = pool.install(|| {
                use rayon::prelude::*;
                jobs.par_iter()
                    .map(|(pod, level, _key)| {
                        let r = run_track(&args, pod, level, &profiles);
                        let k = done.fetch_add(1, Ordering::Relaxed) + 1;
                        eprintln!(
                            "[{k}/{total}] {:<42} {:<8} finish {:>7.2}s  (nominal {:>6.1} mph)  {}",
                            r.track, r.status, r.truck.race_time, r.truck.avg_mph,
                            if r.failure.is_empty() { String::new() } else { r.failure.clone() }
                        );
                        r
                    })
                    .collect()
            });
            results.sort_by(|a, b| a.track.cmp(&b.track));
            let label = match args.profiles.as_ref().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
                Some(p) => format!("profiled-{}", p),
                None => format!("baseline-{}-d{}{}", args.rules, args.difficulty, if args.single { "-single" } else { "" }),
            };
            let meta = RunMeta {
                label,
                ai_speed: args.ai_speed,
                rules: args.rules.clone(),
                difficulty: args.difficulty,
                weather: args.weather,
                max_seconds: args.max_seconds,
                laps: args.laps,
                tuning: args.tune.clone(),
                timestamp: now_stamp(),
            };
            let out = summarize(meta, results);
            if let Some(parent) = args.out.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&args.out, serde_json::to_string_pretty(&out).unwrap()).expect("write results");
            write_history(args.history.as_deref(), &out);
            eprintln!(
                "completion {}/{} ({:.1}%)  truck0 finish mean {:.1}s median {:.1}s  wins {}  all-trucks {:.1}%  all-truck-tracks {}/{}  trucks {:.1}%  truck finish mean {:.1}s median {:.1}s  (nominal speed {:.1} mph)",
                out.finished, out.results.len(), out.completion_rate * 100.0, out.mean_finish_s, out.median_finish_s, out.wins, out.all_finished_avg * 100.0,
                out.all_trucks_finished, out.results.len(), out.truck_completion_rate * 100.0, out.truck_mean_finish_s, out.truck_median_finish_s, out.mean_mph
            );
            if let Some(rep) = &args.report {
                report::write_report(&out, rep, args.history.as_deref());
                eprintln!("report: {}", rep.display());
            }
        }
        "report" => {
            let text = std::fs::read_to_string(&args.out).expect("results json");
            let out: RunFile = serde_json::from_str(&text).expect("parse results");
            let rep = args.report.clone().unwrap();
            report::write_report(&out, &rep, args.history.as_deref());
            eprintln!("report: {}", rep.display());
        }
        "tune" => tuning::tune(&args),
        "train-nn" => neural::train(&args),
        other => panic!("unknown command {other}"),
    }
}
