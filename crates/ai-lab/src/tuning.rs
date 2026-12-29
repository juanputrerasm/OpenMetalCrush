//! Per-track tuning with compute: parallel batches of rollouts are scored on completion first and speed second.
//! Phase 1 samples global control/pace figures; phase 2 mutates a per-segment pace profile (and a few figures)
//! around the best genome, guided by where the truck lost time or needed rescue.

use crate::{
    build_template, load_profiles, result_from_sim, selected_jobs, simulate_perturbed, summarize, write_history, Args,
    Perturb, Profiles, RunMeta, SimResult, TrackResult, TrackTemplate, Tuning,
};
use rayon::prelude::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) | 1)
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f64()
    }
    fn chance(&mut self, p: f64) -> bool {
        self.f64() < p
    }
    fn pick(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }
}

fn hash_str(s: &str) -> u64 {
    let mut h = 1469598103934665603u64;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

fn random_global(rng: &mut Rng) -> Tuning {
    let r = rng.f64();
    let (extra, control, recovery, pace, learn) = if r < 0.35 {
        (true, true, true, true, rng.chance(0.8))
    } else if r < 0.55 {
        (false, false, false, false, false)
    } else if r < 0.72 {
        (true, false, false, true, false)
    } else if r < 0.87 {
        (true, false, true, true, rng.chance(0.5))
    } else {
        (true, true, false, true, rng.chance(0.6))
    };
    Tuning {
        pace_scale: Some(if rng.chance(0.15) { rng.range(0.35, 0.7) } else { rng.range(0.62, 1.08) }),
        segment_pace: None,
        pace_floor: Some(rng.range(0.2, 0.8)),
        pace_drop: Some(rng.range(0.72, 0.98)),
        pace_gain: Some(rng.range(0.0, 0.06)),
        pace_learn: Some(learn),
        slip_ok: Some(rng.range(0.08, 0.34)),
        slip_full: None,
        slip_gain: Some(rng.range(0.4, 2.2)),
        slip_ease: Some(rng.range(0.0, 0.75)),
        yaw_damp: Some(rng.range(0.0, 0.16)),
        oversteer: Some(rng.range(1.2, 2.6)),
        avoid_steer: Some(rng.range(0.25, 0.45)),
        avoid_look_s: Some(rng.range(1.2, 3.2)),
        avoid_margin_ft: Some(rng.range(3.0, 12.0)),
        avoid_close_share: Some(rng.range(0.25, 0.7)),
        avoid_ease: Some(rng.range(0.35, 0.9)),
        avoid_half_width_ft: Some(rng.range(4.0, 9.0)),
        extra_drivers: Some(extra),
        use_control: Some(control),
        use_recovery: Some(recovery),
        use_pace: Some(pace),
    }
}

fn base_pace(t: &Tuning, segments: usize) -> Vec<f64> {
    if let Some(p) = &t.segment_pace {
        let mut v = vec![t.pace_scale.unwrap_or(1.0); segments];
        for (i, f) in p.iter().take(segments).enumerate() {
            v[i] = *f;
        }
        v
    } else {
        vec![t.pace_scale.unwrap_or(1.0); segments]
    }
}

fn mutant(rng: &mut Rng, base: &Tuning, segments: usize, seg_time: &[f64], seg_bad: &[f64], finished: bool) -> Tuning {
    let mut t = base.clone();
    let mut profile = base_pace(base, segments);
    if rng.chance(0.12) {
        return random_global(rng);
    }
    if finished && rng.chance(0.10) {
        // Whole-profile speed-up or slow-down.
        let k = if rng.chance(0.7) { rng.range(1.01, 1.06) } else { rng.range(0.94, 0.99) };
        for f in profile.iter_mut() {
            *f = (*f * k).clamp(0.2, 1.25);
        }
        t.segment_pace = Some(profile);
        return t;
    }
    // Segment mutations.
    let nseg_mut = if rng.chance(0.75) { 1 } else { 2 + rng.pick(2) };
    for _ in 0..nseg_mut {
        let idx = if !finished && !seg_time.is_empty() && rng.chance(0.75) {
            // Weighted pick by incidents and time spent on the segment.
            let weights: Vec<f64> = (0..segments).map(|i| {
                seg_bad.get(i).copied().unwrap_or(0.0) * 4.0 + seg_time.get(i).copied().unwrap_or(0.0) * 0.03 + 0.02
            }).collect();
            let total: f64 = weights.iter().sum();
            let mut r = rng.f64() * total.max(1e-9);
            let mut pick = 0;
            for (i, w) in weights.iter().enumerate() {
                r -= w;
                if r <= 0.0 {
                    pick = i;
                    break;
                }
            }
            pick
        } else {
            rng.pick(segments)
        };
        let dir = if finished {
            if rng.chance(0.55) { rng.range(1.01, 1.06) } else { rng.range(0.95, 0.995) }
        } else if rng.chance(0.65) {
            rng.range(0.72, 0.95)
        } else {
            rng.range(1.02, 1.2)
        };
        profile[idx] = (profile[idx] * dir).clamp(0.18, 1.25);
    }
    t.segment_pace = Some(profile);
    // A global figure now and then.
    if rng.chance(0.45) {
        match rng.pick(20) {
            0 => t.yaw_damp = Some((t.yaw_damp.unwrap_or(0.08) + rng.range(-0.03, 0.03)).clamp(0.0, 0.3)),
            1 => t.slip_gain = Some((t.slip_gain.unwrap_or(1.3) + rng.range(-0.3, 0.3)).clamp(0.2, 3.0)),
            2 => t.slip_ease = Some((t.slip_ease.unwrap_or(0.5) + rng.range(-0.15, 0.15)).clamp(0.0, 1.0)),
            3 => t.slip_ok = Some((t.slip_ok.unwrap_or(0.18) + rng.range(-0.04, 0.04)).clamp(0.03, 0.45)),
            4 => t.pace_floor = Some((t.pace_floor.unwrap_or(0.7) + rng.range(-0.1, 0.1)).clamp(0.15, 0.95)),
            5 => t.pace_drop = Some((t.pace_drop.unwrap_or(0.92) + rng.range(-0.05, 0.05)).clamp(0.5, 1.0)),
            6 => t.pace_gain = Some((t.pace_gain.unwrap_or(0.02) + rng.range(-0.015, 0.015)).clamp(0.0, 0.1)),
            7 => t.oversteer = Some((t.oversteer.unwrap_or(1.8) + rng.range(-0.3, 0.3)).clamp(1.0, 3.0)),
            8 => t.pace_learn = Some(!t.pace_learn.unwrap_or(true)),
            9 => t.use_control = Some(!t.use_control.unwrap_or(true)),
            10 => t.use_recovery = Some(!t.use_recovery.unwrap_or(true)),
            11 => t.use_pace = Some(!t.use_pace.unwrap_or(true)),
            12 => t.extra_drivers = Some(!t.extra_drivers.unwrap_or(true)),
            13 => t.avoid_steer = Some((t.avoid_steer.unwrap_or(0.3) + rng.range(-0.08, 0.08)).clamp(0.1, 0.45)),
            14 => t.avoid_look_s = Some((t.avoid_look_s.unwrap_or(1.6) + rng.range(-0.4, 0.4)).clamp(0.6, 3.5)),
            15 => t.avoid_margin_ft = Some((t.avoid_margin_ft.unwrap_or(5.0) + rng.range(-2.5, 2.5)).clamp(1.0, 14.0)),
            16 => t.avoid_close_share = Some((t.avoid_close_share.unwrap_or(0.45) + rng.range(-0.15, 0.15)).clamp(0.1, 0.9)),
            17 => t.avoid_ease = Some((t.avoid_ease.unwrap_or(0.6) + rng.range(-0.2, 0.2)).clamp(0.1, 1.0)),
            18 => t.avoid_half_width_ft = Some((t.avoid_half_width_ft.unwrap_or(6.0) + rng.range(-1.5, 1.5)).clamp(3.0, 10.0)),
            _ => t.slip_full = Some((t.slip_full.unwrap_or(0.5) + rng.range(-0.1, 0.1)).clamp(0.2, 0.9)),
        }
    }
    t
}

fn fitness(sr: &SimResult, _target: usize, max_seconds: f64) -> f64 {
    let n = sr.n.max(1) as f64;
    let finished = sr.stats.iter().filter(|t| t.finished).count();
    let fin_frac = finished as f64 / n;
    let all_fin = finished == sr.stats.len() && sr.stats.iter().all(|t| t.finished);
    let mean_prog = sr.progress.iter().sum::<f64>() / n;
    let mean_final = sr.final_progress.iter().sum::<f64>() / n;
    let fin_mph: Vec<f64> = sr.stats.iter().filter(|t| t.finished).map(|t| t.avg_mph.max(0.0)).collect();
    let mean_mph = if fin_mph.is_empty() { 0.0 } else { fin_mph.iter().sum::<f64>() / fin_mph.len() as f64 };
    let min_mph = fin_mph.iter().copied().reduce(f64::min).unwrap_or(0.0);
    let field_time = sr.stats.iter().filter(|t| t.finished && t.race_time > 0.0).map(|t| t.race_time).fold(0.0_f64, f64::max);
    let bad: f64 = sr.stats.iter().map(|t| {
        t.missed_events as f64 * 35.0 + t.heli_events as f64 * 70.0 + t.stuck_s * 0.8 + t.air_s * 0.03
    }).sum();
    if all_fin {
        2_000_000.0 + mean_mph * 100.0 + min_mph * 50.0 + mean_prog * 1000.0 - bad - field_time.min(max_seconds) * 0.02
    } else {
        // Completion of every truck dominates; partial field progress ranks the rest.
        500_000.0 * fin_frac + 200_000.0 * mean_prog + 100_000.0 * mean_final + mean_mph * 100.0 + min_mph.min(30.0) * 30.0 - bad
    }
}

struct Candidate {
    tuning: Tuning,
    fitness: f64,
    res: SimResult,
}

fn evaluate_batch(tmpl: &TrackTemplate, args: &Args, cands: &[Tuning], max_seconds: f64, stop_after: Option<f64>) -> Vec<Candidate> {
    let target = 0usize;
    cands
        .par_iter()
        .enumerate()
        .map(|(ci, tune)| {
            let mut init = tmpl.init.clone();
            crate::apply_tuning(&mut init, tune);
            if args.single && init.trucks.len() > 1 {
                init.trucks.truncate(1);
            }
            let perturb = Perturb::for_track(args, &tmpl.track, ci as u64 + 1);
            let res = simulate_perturbed(init, max_seconds, stop_after, perturb).unwrap_or_else(|_| SimResult {
                stats: vec![crate::TruckRun::default()],
                course_ft: tmpl.course_ft,
                steps: 0,
                sim_ms: 0.0,
                n: 1,
                clock: 0.0,
                progress: vec![0.0],
                final_progress: vec![0.0],
                seg_time: vec![0.0; tmpl.segments],
                seg_bad: vec![0.0; tmpl.segments],
                contacts: Vec::new(),
                heli_log: Vec::new(),
                blocker_probe: None,
            });
            let f = fitness(&res, target, max_seconds);
            Candidate { tuning: tune.clone(), fitness: f, res }
        })
        .collect()
}

fn describe(c: &Candidate) -> String {
    let fin = c.res.stats.iter().filter(|t| t.finished).count();
    let n = c.res.stats.len().max(1);
    let mph = if fin > 0 { c.res.stats.iter().filter(|t| t.finished).map(|t| t.avg_mph).sum::<f64>() / fin as f64 } else { 0.0 };
    let prog = c.res.progress.iter().sum::<f64>() / n as f64;
    format!("{}/{} finished mean {:.1} mph progress {:.0}% (fit {:.0})", fin, n, mph, prog * 100.0, c.fitness)
}

pub fn tune(args: &Args) {
    let jobs = selected_jobs(args);
    let workers = if args.workers > 0 { args.workers } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) };
    let pool = rayon::ThreadPoolBuilder::new().num_threads(workers).build().expect("thread pool");
    let mut profiles: Profiles = match &args.profiles {
        Some(p) => load_profiles(p),
        None => args.profiles_out.as_ref().and_then(|p| if p.exists() { Some(load_profiles(p)) } else { None }).unwrap_or_default(),
    };
    let trials = args.trials.max(1);
    let batch_size = workers.clamp(4, 16).min(trials).max(1);
    let max_seconds = args.tune_timeout.unwrap_or(args.max_seconds);
    let total = jobs.len();
    eprintln!("ai-lab tune: {} tracks, {} trials each, batch {}, timeout {:.0}s, {} workers", total, trials, batch_size, max_seconds, workers);
    let done = AtomicUsize::new(0);
    let started = std::time::Instant::now();
    let updates: Vec<(String, Tuning, String)> = pool.install(|| {
        jobs.par_iter()
            .map(|(pod, level, key)| {
                let tmpl = match build_template(args, pod, level) {
                    Ok(t) => t,
                    Err(e) => return (key.clone(), Tuning::default(), format!("build error: {e}")),
                };
                let rng_seed = args.seed ^ hash_str(key) ^ hash_str(&args.tune.pace_scale.map(|v| v.to_string()).unwrap_or_default());
                let mut rng = Rng::new(rng_seed);
                let best_tuning = profiles.profiles.get(key).cloned().unwrap_or_else(|| args.tune.clone());
                let init_res = evaluate_batch(&tmpl, args, std::slice::from_ref(&best_tuning), max_seconds, None);
                let mut best = init_res.into_iter().next().unwrap();
                let initial = describe(&best);
                let mut eval_count = 1usize;
                let mut seg_time = best.res.seg_time.clone();
                let mut seg_bad = best.res.seg_bad.clone();
                let mut round = 0usize;
                let explore_rounds = ((trials / 2).max(1) + batch_size - 1) / batch_size;
                while eval_count < trials {
                    round += 1;
                    let n = batch_size.min(trials - eval_count);
                    let exploring = round <= explore_rounds && !(best.res.stats.first().is_some_and(|t| t.finished) && round > explore_rounds / 2);
                    let cands: Vec<Tuning> = (0..n)
                        .map(|_| {
                            if exploring {
                                random_global(&mut rng)
                            } else {
                                mutant(&mut rng, &best.tuning, tmpl.segments, &seg_time, &seg_bad, best.res.stats.first().is_some_and(|t| t.finished))
                            }
                        })
                        .collect();
                    let stop_after = best.res.stats.first().filter(|t| t.finished).map(|t| {
                        let time = if t.best_lap > 0.0 { t.best_lap } else { t.race_time };
                        time.max(1.0) * 1.02
                    });
                    let results = evaluate_batch(&tmpl, args, &cands, max_seconds, stop_after);
                    eval_count += n;
                    for c in results {
                        if c.fitness > best.fitness + 1e-6 {
                            best = c;
                            seg_time = best.res.seg_time.clone();
                            seg_bad = best.res.seg_bad.clone();
                        }
                    }
                }
                let final_desc = describe(&best);
                let k = done.fetch_add(1, Ordering::Relaxed) + 1;
                eprintln!(
                    "[{k}/{total}] {:<38} {} -> {} ({:.1}s elapsed)",
                    key,
                    initial,
                    final_desc,
                    started.elapsed().as_secs_f64()
                );
                (key.clone(), best.tuning, final_desc)
            })
            .collect()
    });
    for (key, tuning, _desc) in &updates {
        profiles.profiles.insert(key.clone(), tuning.clone());
    }
    let out_path: PathBuf = args.profiles_out.clone().unwrap_or_else(|| PathBuf::from("ai-lab-out/profiles.json"));
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&out_path, serde_json::to_string_pretty(&profiles).unwrap()).expect("write profiles");
    eprintln!("profiles: {} ({} tracks)", out_path.display(), profiles.profiles.len());

    // Evaluate the tuned profiles on the same jobs and write a run file + report for the dashboard.
    if args.out.extension().is_some() {
        let out_results: Vec<TrackResult> = pool.install(|| {
            jobs.par_iter()
                .map(|(pod, level, _key)| {
                    let key = crate::track_key(pod, level);
                    let tmpl = build_template(args, pod, level);
                    match tmpl {
                        Ok(t) => {
                            let tuning = profiles.profiles.get(&key).cloned().unwrap_or_default();
                            let mut init = t.init.clone();
                            crate::apply_tuning(&mut init, &tuning);
                            if args.single && init.trucks.len() > 1 {
                                init.trucks.truncate(1);
                            }
                            let t0 = std::time::Instant::now();
                            let sim = simulate_perturbed(init, args.max_seconds, None, Perturb::for_track(args, &key, 0));
                            let ms = t0.elapsed().as_secs_f64() * 1000.0;
                            result_from_sim(&t, &tuning, args, sim, ms)
                        }
                        Err(e) => TrackResult { track: key, status: "error".into(), error: Some(e), failure: "load error".into(), ..Default::default() },
                    }
                })
                .collect()
        });
        let finished: Vec<f64> = out_results.iter().filter(|r| r.status == "finished").map(|r| r.truck.avg_mph).collect();
        let fin = finished.len();
        let mean_mph = if fin > 0 { finished.iter().sum::<f64>() / fin as f64 } else { 0.0 };
        let mut sorted = finished.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median_mph = if fin == 0 { 0.0 } else if fin % 2 == 1 { sorted[fin / 2] } else { (sorted[fin / 2 - 1] + sorted[fin / 2]) / 2.0 };
        let all_frac = if out_results.is_empty() { 0.0 } else { out_results.iter().map(|r| if r.trucks > 0 { r.finished_count as f64 / r.trucks as f64 } else { 0.0 }).sum::<f64>() / out_results.len() as f64 };
        let meta = RunMeta {
            label: format!("tuned-{}t", trials),
            ai_speed: args.ai_speed,
            rules: args.rules.clone(),
            difficulty: args.difficulty,
            weather: args.weather,
            max_seconds: args.max_seconds,
            laps: args.laps,
            tuning: args.tune.clone(),
            timestamp: crate::now_stamp(),
        };
        let out = summarize(
            meta,
            {
                let mut r = out_results;
                r.sort_by(|a, b| a.track.cmp(&b.track));
                r
            },
        );
        let _ = (&mean_mph, &median_mph, &all_frac);
        if let Some(parent) = args.out.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&args.out, serde_json::to_string_pretty(&out).unwrap()).expect("write results");
        write_history(args.history.as_deref(), &out);
        eprintln!(
            "tuned completion {}/{} ({:.1}%)  mean {:.1} mph  median {:.1} mph  all-trucks {:.1}%",
            out.finished, out.results.len(), out.completion_rate * 100.0, out.mean_mph, out.median_mph, out.all_finished_avg * 100.0
        );
        if let Some(rep) = &args.report {
            crate::report::write_report(&out, rep, args.history.as_deref());
            eprintln!("report: {}", rep.display());
        }
    }
}
