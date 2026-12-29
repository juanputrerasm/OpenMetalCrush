//! Neural-network computer driver training: imitate the tuned OMC drivers from recorded state/control pairs, then
//! let evolutionary or perturbation training refine the policy.

use crate::{build_template, build_template_weather, load_profiles, selected_jobs, simulate_collect, simulate_collect_policy, simulate, simulate_perturbed, apply_tuning, Args, NeuralSample, RunMeta, summarize, result_from_sim, now_stamp};
use omc_sim::neural_driver::{NeuralPolicy, NEURAL_OUTPUTS, NEURAL_STEER_LIMIT};
use rayon::prelude::*;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

/// Layer offsets into the flat `weights`/`biases` arrays.
fn layer_offsets(dims: &[usize]) -> (Vec<usize>, Vec<usize>) {
    let mut wo = Vec::new();
    let mut bo = Vec::new();
    let (mut w, mut b) = (0usize, 0usize);
    for pair in dims.windows(2) {
        wo.push(w);
        bo.push(b);
        w += pair[0] * pair[1];
        b += pair[1];
    }
    (wo, bo)
}

fn encode_for_training(policy: &NeuralPolicy, x: &[f64]) -> (Vec<f64>, Option<([f64; 64], [[f64; 9]; 64])>) {
    if policy.attn_weights.len() == 9 && x.len() >= 608 {
        const TOK_OFF: usize = 32;
        const NTOK: usize = 64;
        let mut toks = [[0.0f64; 9]; NTOK];
        let mut scores = [0.0f64; NTOK];
        let mut maxs = f64::NEG_INFINITY;
        for k in 0..NTOK {
            let base = TOK_OFF + k * 9;
            let mut dot = policy.attn_bias;
            for j in 0..9 {
                let v = x.get(base + j).copied().unwrap_or(0.0).clamp(-5.0, 5.0);
                toks[k][j] = v;
                dot += policy.attn_weights[j] * v;
            }
            scores[k] = dot;
            maxs = maxs.max(dot);
        }
        let mut sum = 0.0;
        for sc in &mut scores { *sc = (*sc - maxs).exp(); sum += *sc; }
        let mut probs = [0.0f64; NTOK];
        for k in 0..NTOK { probs[k] = scores[k] / sum.max(1e-12); }
        let mut pooled = [0.0f64; 9];
        for k in 0..NTOK { for j in 0..9 { pooled[j] += probs[k] * toks[k][j]; } }
        let mut out = Vec::with_capacity(x.len() - NTOK * 9 + 9);
        out.extend_from_slice(&x[..TOK_OFF]);
        out.extend_from_slice(&pooled);
        out.extend_from_slice(&x[TOK_OFF + NTOK * 9..]);
        (out, Some((probs, toks)))
    } else {
        (x.to_vec(), None)
    }
}

#[allow(clippy::too_many_arguments)]
fn sample_loss_grad_fast(
    policy: &NeuralPolicy,
    sample: &NeuralSample,
    wo: &[usize],
    bo: &[usize],
    aoff: &[usize],
    acts: &mut [f64],
    delta: &mut [f64],
    delta2: &mut [f64],
    grad_w: &mut [f64],
    grad_b: &mut [f64],
    grad_attn_w: &mut [f64; 9],
    grad_attn_b: &mut f64,
) -> f64 {
    let layers = policy.dims.len() - 1;
    let inp0 = policy.dims[0];
    let (encoded, attn_cache) = encode_for_training(policy, &sample.x);
    for i in 0..inp0 {
        acts[aoff[0] + i] = encoded.get(i).copied().unwrap_or(0.0).clamp(-5.0, 5.0);
    }
    for l in 0..layers {
        let inp = policy.dims[l];
        let out = policy.dims[l + 1];
        let in_off = aoff[l];
        let out_off = aoff[l + 1];
        for o in 0..out {
            let mut sum = policy.biases[bo[l] + o];
            let row = wo[l] + o * inp;
            for i in 0..inp {
                sum += policy.weights[row + i] * acts[in_off + i];
            }
            acts[out_off + o] = if l + 1 == layers { sum } else { sum.tanh() };
        }
    }
    let last_off = aoff[layers];
    let z0 = acts[last_off];
    let z1 = acts[last_off + 1];
    let steer = z0.tanh();
    let (raw_steer, raw_speed) = NeuralPolicy::base_hints(&sample.x);
    let base_steer = raw_steer * policy.steer_hint_scale + policy.steer_hint_bias;
    let base_speed = raw_speed * policy.speed_hint_scale + policy.speed_hint_bias;
    let ss = if policy.steer_scale.abs() > 1e-6 { policy.steer_scale } else { 1.0 };
    let vs = if policy.speed_scale.abs() > 1e-6 { policy.speed_scale } else { 1.0 };
    let t_steer = sample.y[0] / ss - base_steer;
    let t_speed = sample.y[1] / vs - base_speed;
    let d_steer = steer - t_steer;
    let d_speed = z1 - t_speed;
    let loss = 0.5 * d_steer * d_steer + 0.5 * d_speed * d_speed;
    delta[0] = d_steer * (1.0 - steer * steer);
    delta[1] = d_speed;
    for l in (0..layers).rev() {
        let inp = policy.dims[l];
        let out = policy.dims[l + 1];
        let in_off = aoff[l];
        for o in 0..out {
            let d = delta[o];
            grad_b[bo[l] + o] += d;
            let row = wo[l] + o * inp;
            for i in 0..inp {
                grad_w[row + i] += d * acts[in_off + i];
            }
        }
        if l > 0 {
            for i in 0..inp {
                let mut sum = 0.0;
                for o in 0..out {
                    sum += policy.weights[wo[l] + o * inp + i] * delta[o];
                }
                let av = acts[in_off + i];
                delta2[i] = sum * (1.0 - av * av);
            }
            delta[..inp].copy_from_slice(&delta2[..inp]);
        } else if let Some((probs, toks)) = attn_cache.as_ref() {
            let out0 = policy.dims[1];
            let mut gp = [0.0f64; 64];
            for k in 0..64 {
                let mut acc = 0.0;
                for j in 0..9 {
                    let idx = 32 + j;
                    let mut g = 0.0;
                    for o in 0..out0 {
                        g += policy.weights[wo[0] + o * inp + idx] * delta[o];
                    }
                    acc += g * toks[k][j];
                }
                gp[k] = acc;
            }
            let mut mean = 0.0;
            for k in 0..64 { mean += probs[k] * gp[k]; }
            for k in 0..64 {
                let ds = probs[k] * (gp[k] - mean);
                *grad_attn_b += ds;
                for j in 0..9 { grad_attn_w[j] += ds * toks[k][j]; }
            }
        }
    }
    loss
}

fn train_mlp(policy: &mut NeuralPolicy, samples: &[NeuralSample], epochs: usize, lr: f64, seed: u64, parallel: bool, freeze_hidden: bool) {
    if samples.is_empty() || !policy.valid() { return; }
    let nw = policy.weights.len();
    let nb = policy.biases.len();
    let (wo_l, bo_l) = layer_offsets(&policy.dims);
    let mut aoff = vec![0usize; policy.dims.len()];
    for l in 1..policy.dims.len() { aoff[l] = aoff[l - 1] + policy.dims[l - 1]; }
    let acts_len: usize = policy.dims.iter().sum();
    let max_dim = policy.dims.iter().copied().max().unwrap_or(0);
    let last_w_start = nw - policy.dims[policy.dims.len() - 2] * policy.dims[policy.dims.len() - 1];
    let last_b_start = nb - policy.dims[policy.dims.len() - 1];
    let train_cols: Option<(usize, usize)> = match (std::env::var("NN_TRAIN_COLS_LO"), std::env::var("NN_TRAIN_COLS_HI")) {
        (Ok(a), Ok(b)) => Some((a.parse().unwrap_or(0), b.parse().unwrap_or(0))),
        _ => None,
    };
    let first_layer_n = policy.dims[0] * policy.dims[1];
    let (mut mw, mut vw) = (vec![0.0; nw], vec![0.0; nw]);
    let (mut mb, mut vb) = (vec![0.0; nb], vec![0.0; nb]);
    let (mut maw, mut vaw) = (vec![0.0; 9], vec![0.0; 9]);
    let (mut mab, mut vab) = (0.0f64, 0.0f64);
    let (b1, b2, eps): (f64, f64, f64) = (0.9, 0.999, 1e-8);
    let mut order: Vec<usize> = (0..samples.len()).collect();
    let mut rng = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) | 1;
    let mut next = || { rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17; (rng >> 11) as f64 / (1u64 << 53) as f64 };
    let batch_size = 128usize;
    let mut step = 0usize;
    let base_lr = lr;
    for epoch in 0..epochs {
        let frac = epoch as f64 / epochs.max(1) as f64;
        let lr = base_lr * (0.05 + 0.95 * 0.5 * (1.0 + (std::f64::consts::PI * frac).cos()));
        for i in (1..order.len()).rev() {
            let j = (next() * (i + 1) as f64) as usize;
            order.swap(i, j);
        }
        let mut total_loss = 0.0;
        for chunk in order.chunks(batch_size) {
            let run = |sub: &[usize]| {
                let mut gw = vec![0.0; nw];
                let mut gb = vec![0.0; nb];
                let mut agw = [0.0f64; 9];
                let mut agb = 0.0f64;
                let mut acts = vec![0.0; acts_len];
                let mut delta = vec![0.0; max_dim];
                let mut delta2 = vec![0.0; max_dim];
                let mut loss = 0.0;
                for &idx in sub {
                    loss += sample_loss_grad_fast(policy, &samples[idx], &wo_l, &bo_l, &aoff, &mut acts, &mut delta, &mut delta2, &mut gw, &mut gb, &mut agw, &mut agb);
                }
                (loss, gw, gb, agw, agb)
            };
            let nthreads = if parallel { rayon::current_num_threads().min(chunk.len()).max(1) } else { 1 };
            let per = (chunk.len() + nthreads - 1) / nthreads;
            let partial: Vec<(f64, Vec<f64>, Vec<f64>, [f64; 9], f64)> = if nthreads > 1 {
                chunk.par_chunks(per).map(&run).collect()
            } else {
                vec![run(chunk)]
            };
            let mut gw = vec![0.0; nw];
            let mut gb = vec![0.0; nb];
            let mut agw = [0.0f64; 9];
            let mut agb = 0.0f64;
            for (loss, w, b, aw, ab) in partial {
                total_loss += loss;
                for i in 0..nw { gw[i] += w[i]; }
                for i in 0..nb { gb[i] += b[i]; }
                for j in 0..9 { agw[j] += aw[j]; }
                agb += ab;
            }
            let inv = 1.0 / chunk.len().max(1) as f64;
            // Clip the batch gradient norm: Adam with a large step can blow up on a bad mini-batch.
            let mut norm2 = 0.0;
            for v in &gw { norm2 += (v * inv).powi(2); }
            for v in &gb { norm2 += (v * inv).powi(2); }
            let clip = if norm2 > 25.0 { 5.0 / norm2.sqrt() } else { 1.0 };
            step += 1;
            let b1t = 1.0 - b1.powi(step as i32);
            let b2t = 1.0 - b2.powi(step as i32);
            for i in 0..nw {
                if freeze_hidden && i < last_w_start { continue; }
                if let Some((lo, hi)) = train_cols {
                    if i >= first_layer_n { continue; }
                    let col = i % policy.dims[0];
                    if col < lo || col >= hi { continue; }
                }
                let g = gw[i] * inv * clip + 1e-5 * policy.weights[i];
                mw[i] = b1 * mw[i] + (1.0 - b1) * g;
                vw[i] = b2 * vw[i] + (1.0 - b2) * g * g;
                policy.weights[i] -= lr * (mw[i] / b1t) / ((vw[i] / b2t).sqrt() + eps);
            }
            for i in 0..nb {
                if freeze_hidden && i < last_b_start { continue; }
                if train_cols.is_some() { continue; }
                let g = gb[i] * inv * clip;
                mb[i] = b1 * mb[i] + (1.0 - b1) * g;
                vb[i] = b2 * vb[i] + (1.0 - b2) * g * g;
                policy.biases[i] -= lr * (mb[i] / b1t) / ((vb[i] / b2t).sqrt() + eps);
            }
            if policy.attn_weights.len() == 9 && train_cols.is_none() {
                for j in 0..9 {
                    let g = agw[j] * inv * clip;
                    maw[j] = b1 * maw[j] + (1.0 - b1) * g;
                    vaw[j] = b2 * vaw[j] + (1.0 - b2) * g * g;
                    policy.attn_weights[j] -= lr * (maw[j] / b1t) / ((vaw[j] / b2t).sqrt() + eps);
                }
                let g = agb * inv * clip;
                mab = b1 * mab + (1.0 - b1) * g;
                vab = b2 * vab + (1.0 - b2) * g * g;
                policy.attn_bias -= lr * (mab / b1t) / ((vab / b2t).sqrt() + eps);
            }
        }
        eprintln!("epoch {}/{}: loss {:.5}", epoch + 1, epochs, total_loss / samples.len() as f64);
    }
}

struct TrafficItem {
    feat: [f64; 15],
    out0: f64,
    out1: f64,
    hs: f64,
    hv: f64,
    y0: f64,
    y1: f64,
}

fn fit_traffic_branch(policy: &mut NeuralPolicy, samples: &[NeuralSample], epochs: usize, lr: f64) {
    let mut base = policy.clone();
    base.traffic_branch_hidden_weights.clear();
    base.traffic_branch_hidden_biases.clear();
    base.traffic_branch_out_weights.clear();
    base.traffic_branch_out_biases.clear();
    let mut items: Vec<TrafficItem> = Vec::new();
    for sm in samples {
        if sm.x.len() < 892 { continue; }
        let mut any = false;
        let mut feat = [0.0f64; 15];
        for i in 0..15 {
            let v = sm.x[775 + i];
            feat[i] = v;
            if v != 0.0 { any = true; }
        }
        if !any { continue; }
        let out = base.forward(&sm.x);
        let (bs, bv) = NeuralPolicy::base_hints(&sm.x);
        let hs = bs * base.steer_hint_scale + base.steer_hint_bias;
        let hv = bv * base.speed_hint_scale + base.speed_hint_bias;
        items.push(TrafficItem { feat, out0: out[0], out1: out[1], hs, hv, y0: sm.y[0], y1: sm.y[1] });
        if items.len() >= 45000 { break; }
    }
    if items.is_empty() { eprintln!("traffic branch: no traffic-feature samples"); return; }
    let h = 32usize;
    let mut rng = 0x9e3779b97f4a7c15u64;
    let mut next = || { rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17; (rng >> 11) as f64 / (1u64 << 53) as f64 };
    let mut hw: Vec<f64> = (0..h*15).map(|_| (next()*2.0-1.0)*0.15).collect();
    let mut hb: Vec<f64> = (0..h).map(|_| (next()*2.0-1.0)*0.05).collect();
    let mut ow: Vec<f64> = (0..2*h).map(|_| (next()*2.0-1.0)*0.02).collect();
    let mut ob: Vec<f64> = vec![0.0; 2];
    let nw = hw.len()+hb.len()+ow.len()+ob.len();
    let offsets = [0usize, h*15, h*15+h, h*15+h+2*h, nw];
    let mut adam_m = vec![0.0f64; nw];
    let mut adam_v = vec![0.0f64; nw];
    let (b1, b2, eps): (f64,f64,f64) = (0.9, 0.999, 1e-8);
    let steer_scale = if base.steer_scale.abs() > 1e-6 { base.steer_scale } else { 1.0 };
    let speed_scale = if base.speed_scale.abs() > 1e-6 { base.speed_scale } else { 1.0 };
    let mut step = 0usize;
    let inv = 1.0 / items.len() as f64;
    for ep in 0..epochs {
        let mut g = vec![0.0f64; nw];
        let mut loss = 0.0;
        for it in &items {
            let mut hidden = [0.0f64; 32];
            for j in 0..h {
                let base_i = j*15;
                let mut z = hb[j];
                for i in 0..15 { z += hw[base_i+i]*it.feat[i]; }
                hidden[j] = z.tanh();
            }
            let mut ds = ob[0];
            let mut dv = ob[1];
            for j in 0..h {
                ds += ow[j]*hidden[j];
                dv += ow[h+j]*hidden[j];
            }
            let z0 = it.out0 + ds;
            let t0 = z0.tanh();
            let pred0 = (it.hs + t0) * steer_scale;
            let pred1 = (it.hv + it.out1 + dv) * speed_scale;
            let e0 = pred0 - it.y0;
            let e1 = pred1 - it.y1;
            loss += 0.5 * (e0*e0 + e1*e1);
            let gds = e0 * steer_scale * (1.0 - t0*t0);
            let gdv = e1 * speed_scale;
            g[offsets[3]] += gds;
            g[offsets[3]+1] += gdv;
            let mut dh = [0.0f64; 32];
            for j in 0..h {
                let hj = hidden[j];
                g[offsets[2]+j] += gds * hj;
                g[offsets[2]+h+j] += gdv * hj;
                let dj = (gds*ow[j] + gdv*ow[h+j]) * (1.0 - hj*hj);
                dh[j] = dj;
                g[offsets[1]+j] += dj;
            }
            for j in 0..h {
                let dj = dh[j];
                let base_i = j*15;
                for i in 0..15 { g[offsets[0]+base_i+i] += dj * it.feat[i]; }
            }
        }
        step += 1;
        let b1t = 1.0 - b1.powi(step as i32);
        let b2t = 1.0 - b2.powi(step as i32);
        for k in 0..nw {
            let gk = g[k] * inv;
            adam_m[k] = b1*adam_m[k] + (1.0-b1)*gk;
            adam_v[k] = b2*adam_v[k] + (1.0-b2)*gk*gk;
            let upd = lr * (adam_m[k]/b1t) / ((adam_v[k]/b2t).sqrt() + eps);
            if k < offsets[1] { hw[k] -= upd; }
            else if k < offsets[2] { hb[k-offsets[1]] -= upd; }
            else if k < offsets[3] { ow[k-offsets[2]] -= upd; }
            else { ob[k-offsets[3]] -= upd; }
        }
        if ep % 5 == 0 || ep == epochs-1 {
            eprintln!("traffic epoch {}/{}: loss {:.5}", ep+1, epochs, loss*inv);
        }
    }
    policy.traffic_branch_hidden_weights = hw;
    policy.traffic_branch_hidden_biases = hb;
    policy.traffic_branch_out_weights = ow;
    policy.traffic_branch_out_biases = ob;
    eprintln!("traffic branch fitted on {} samples, {} hidden units", items.len(), h);
}

fn prepare_teacher_policy(lp: &NeuralPolicy, init: &mut omc_sim::init::SessionInit, single: bool, weather: i32) -> NeuralPolicy {
    let mut local_lp = lp.clone();
    // Training-only weather teachers: wet/frozen grip needs a gentler speed scale so the
    // demonstrations stay on the road and give useful control labels.
    if weather == 4 { local_lp.speed_scale *= 0.87; }
    else if weather == 5 { local_lp.speed_scale *= 0.80; }
    let mut probe_init = init.clone();
    if single && probe_init.trucks.len() > 1 { probe_init.trucks.truncate(1); }
    if let Ok(probe) = omc_sim::session::Session::new(probe_init) {
        let feats = probe.neural_features(0);
        if local_lp.has_setup_selector() {
            if let Some((transfer, tire_cut, suspension)) = local_lp.setup_choice(&feats) {
                if let Ok(setup) = serde_json::from_value::<omc_sim::init::TruckSetupInit>(serde_json::json!({
                    "transferSetting": transfer, "tireCut": tire_cut, "suspension": suspension
                })) {
                    for t in init.trucks.iter_mut() { t.setup = Some(setup.clone()); }
                }
            }
        }
        if local_lp.has_pace_selector() {
            let pace = if std::env::var_os("NN_TEACHER_PACE_ZERO").is_some() {
                0.0
            } else {
                local_lp.pace_choice(&feats).unwrap_or(0.0)
            };
            local_lp.pace_fixed = Some(pace);
        }
        if local_lp.has_line_selector() {
            local_lp.line_fixed = local_lp.line_choice(&feats);
        }
    }
    local_lp
}

pub fn train(args: &Args) {
    if args.nn_per_track {
        train_per_track(args);
        return;
    }
    let profiles = args.profiles.as_ref().map(|p| load_profiles(p)).unwrap_or_default();
    let policy_teacher: Option<NeuralPolicy> = args.nn_policy_teacher.as_ref().and_then(|p| {
        std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str::<NeuralPolicy>(&t).ok())
    }).filter(|p| p.valid());
    let fit_traffic = std::env::var_os("NN_FIT_TRAFFIC_BRANCH").is_some();
    let initial_student = if fit_traffic { crate::neural_policy(args) } else { None };
    let jobs = selected_jobs(args);
    let weathers: Vec<i32> = if args.weathers.is_empty() { vec![args.weather] } else { args.weathers.clone() };
    let wjobs: Vec<(PathBuf, String, String, i32)> = jobs.iter().flat_map(|(p, l, k)| weathers.iter().map(move |&w| (p.clone(), l.clone(), k.clone(), w))).collect();
    let workers = if args.workers > 0 { args.workers } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) };
    let pool = rayon::ThreadPoolBuilder::new().num_threads(workers).build().expect("thread pool");
    let started = std::time::Instant::now();
    eprintln!("ai-lab train-nn: {} tracks x {} weathers, {} samples/track, every {} steps, {} workers", jobs.len(), weathers.len(), args.nn_samples, args.nn_every, workers);
    let collected: Vec<(String, bool, Vec<NeuralSample>)> = pool.install(|| wjobs.par_iter().map(|(pod, level, key, weather)| {
        let tmpl = match build_template_weather(args, pod, level, *weather) {
            Ok(t) => t,
            Err(e) => { eprintln!("{key} w{weather}: build error {e}"); return (key.clone(), false, Vec::new()); }
        };
        let tuning = profiles.profiles.get(key).cloned().unwrap_or_else(|| args.tune.clone());
        let mut init = tmpl.init.clone();
        apply_tuning(&mut init, &tuning);
        if args.single && init.trucks.len() > 1 { init.trucks.truncate(1); }
        // Initial demonstration states are clean; `--perturb` enriches DAgger rounds with perturbed states.
        let res = if let Some(lp) = policy_teacher.as_ref() {
            let local_lp = prepare_teacher_policy(lp, &mut init, args.single, *weather);
            init.ai_neural = Some(local_lp.clone());
            simulate_collect_policy(init, args.max_seconds, args.nn_every, args.nn_samples, None, &local_lp)
        } else if let Some(st) = initial_student.as_ref() {
            init.ai_neural = Some(st.clone());
            init.ai_neural_teacher = true;
            simulate_collect(init, args.max_seconds, args.nn_every, args.nn_samples, None)
        } else {
            simulate_collect(init, args.max_seconds, args.nn_every, args.nn_samples, None)
        };
        match res {
            Ok((sim, samples)) => {
                let ok = sim.stats.iter().any(|s| s.finished);
                eprintln!("  {key:<38} w{weather} samples {:5} finished {}/{}", samples.len(), sim.stats.iter().filter(|s| s.finished).count(), sim.n);
                (key.clone(), ok, samples)
            }
            Err(e) => { eprintln!("  {key}: {e}"); (key.clone(), false, Vec::new()) }
        }
    }).collect());
    let tracks_ok = collected.iter().filter(|(_, ok, _)| *ok).count();
    // Only learn from teacher runs that actually finished: a failed teacher's final states are not a
    // demonstration of how to complete the track. `--nn-focus` repeats samples from named tracks so
    // rare remaining failures get more gradient without any per-track runtime parameters.
    let focus_terms: Vec<String> = args.nn_focus.as_deref().map(|f| f.split(',').map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect()).unwrap_or_default();
    let speed_target_scale = args.nn_speed_target_scale.clamp(0.1, 2.0);
    let scale_sample = |mut sm: NeuralSample| -> NeuralSample {
        if (speed_target_scale - 1.0).abs() > 1e-9 {
            sm.y[1] = (sm.y[1] * speed_target_scale).clamp(0.0, 1.25);
        }
        sm
    };
    let mut samples: Vec<NeuralSample> = Vec::new();
    for (key, ok, s) in collected.into_iter() {
        if !ok { continue; }
        let lk = key.to_lowercase();
        let reps = if focus_terms.iter().any(|w| lk.contains(w)) { args.nn_focus_weight.max(1) } else { 1 };
        for _ in 0..reps { samples.extend(s.iter().cloned().map(&scale_sample)); }
    }
    eprintln!("collected {} samples from {} track-weather runs ({} with a finisher) in {:.1}s", samples.len(), wjobs.len(), tracks_ok, started.elapsed().as_secs_f64());
    if samples.is_empty() { eprintln!("no samples"); return; }
    let input_dim = samples[0].x.len();
    let mean_y = |k: usize| samples.iter().map(|s| s.y[k]).sum::<f64>() / samples.len() as f64;
    for k in 0..2 {
        let m = mean_y(k);
        let v = samples.iter().map(|s| (s.y[k] - m).powi(2)).sum::<f64>() / samples.len() as f64;
        eprintln!("target {k}: mean {m:.3} var {v:.4} min {:.3} max {:.3}", samples.iter().map(|s| s.y[k]).fold(f64::INFINITY, f64::min), samples.iter().map(|s| s.y[k]).fold(f64::NEG_INFINITY, f64::max));
    }
    if samples.iter().any(|s| s.x.len() != input_dim) { eprintln!("inconsistent feature lengths"); return; }
    let model_input_dim = if args.nn_attn { input_dim.saturating_sub(576) + 9 } else { input_dim };
    let mut dims = vec![model_input_dim];
    dims.extend(args.nn_hidden.iter().copied().filter(|&h| h > 0));
    dims.push(NEURAL_OUTPUTS);
    let loaded = crate::neural_policy(args).filter(|p| p.dims == dims);
    let loaded_is_zero = loaded.as_ref().is_some_and(|p| p.weights.iter().all(|w| *w == 0.0));
    let mut policy = if let Some(p) = loaded.as_ref().filter(|_| !loaded_is_zero) {
        let mut p = p.clone();
        // Keep the loaded output scales: the loss below divides targets by these scales, so fine-tuning starts
        // from exactly the loaded policy's behaviour.
        let _ = &mut p;
        p
    } else {
        // Random initialization is essential: an all-zero network has zero hidden activations and no
        // gradient can reach the first-layer weights (only the final biases move).
        NeuralPolicy::new(dims, args.seed ^ (input_dim as u64) << 32 ^ samples.len() as u64)
    };
    if args.nn_attn && policy.attn_weights.len() != 9 {
        let mut rng = (args.seed ^ 0xa77e).wrapping_mul(6364136223846793005) | 1;
        let mut next = || { rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17; (rng >> 11) as f64 / (1u64 << 53) as f64 };
        policy.attn_weights = (0..9).map(|_| (next() * 2.0 - 1.0) * 0.15).collect();
        policy.attn_bias = 0.0;
    }
    // Without DAgger, train immediately. With DAgger, a loaded policy (or the zero-residual base when
    // `--nn` is an all-zero policy) drives first and gets teacher labels on the states it visits.
    let fit_weather_speed = std::env::var_os("NN_FIT_WEATHER_SPEED").is_some();
    if args.nn_dagger_rounds == 0 && !fit_weather_speed && !fit_traffic {
        train_mlp(&mut policy, &samples, args.nn_epochs.max(1), args.nn_lr, args.seed ^ 0x51ed, true, args.nn_freeze_hidden);
    }
    let dagger_cap = args.nn_samples.min(900);
    let rounds = args.nn_dagger_rounds.max(1);
    for round in 0..args.nn_dagger_rounds {
        let student = if round == 0 && loaded_is_zero { loaded.clone().expect("checked") } else { policy.clone() };
        let extra: Vec<Vec<NeuralSample>> = pool.install(|| wjobs.par_iter().map(|(pod, level, key, weather)| {
            let tmpl = match build_template_weather(args, pod, level, *weather) {
                Ok(t) => t,
                Err(_) => return Vec::new(),
            };
            let tuning = profiles.profiles.get(key).cloned().unwrap_or_else(|| args.tune.clone());
            let mut init = tmpl.init.clone();
            apply_tuning(&mut init, &tuning);
            if args.single && init.trucks.len() > 1 { init.trucks.truncate(1); }
            let pert = crate::Perturb::for_track(args, key, round as u64 + 1);
            // Match `run_track`/in-game setup: choose the student's setup and per-track pace boost
            // from the initial map signature instead of letting the pace classifier latch later
            // from a slightly moved truck state during DAgger collection.
            let mut student_lp = student.clone();
            {
                let mut probe_init = init.clone();
                if args.single && probe_init.trucks.len() > 1 { probe_init.trucks.truncate(1); }
                if let Ok(probe) = omc_sim::session::Session::new(probe_init) {
                    let feats = probe.neural_features(0);
                    if student_lp.has_setup_selector() {
                        if let Some((transfer, tire_cut, suspension)) = student_lp.setup_choice(&feats) {
                            if let Ok(setup) = serde_json::from_value::<omc_sim::init::TruckSetupInit>(serde_json::json!({
                                "transferSetting": transfer, "tireCut": tire_cut, "suspension": suspension
                            })) {
                                for t in init.trucks.iter_mut() { t.setup = Some(setup.clone()); }
                            }
                        }
                    }
                    if student_lp.has_pace_selector() {
                        student_lp.pace_fixed = student_lp.pace_choice(&feats);
                    }
                    if student_lp.has_line_selector() {
                        student_lp.line_fixed = student_lp.line_choice(&feats);
                    }
                }
            }
            if let Some(lp) = policy_teacher.as_ref() {
                let local_lp = prepare_teacher_policy(lp, &mut init, args.single, *weather);
                init.ai_neural = Some(student_lp);
                match simulate_collect_policy(init, args.max_seconds, args.nn_every, dagger_cap, pert, &local_lp) {
                    Ok((_, s)) => s,
                    Err(_) => Vec::new(),
                }
            } else {
                init.ai_neural = Some(student_lp);
                init.ai_neural_teacher = true;
                match simulate_collect(init, args.max_seconds, args.nn_every, dagger_cap, pert) {
                    Ok((_, s)) => s,
                    Err(_) => Vec::new(),
                }
            }
        }).collect());
        let mut new_samples: Vec<NeuralSample> = Vec::new();
        for (key, s) in wjobs.iter().map(|(_, _, k, _)| k).zip(extra.into_iter()) {
            let lk = key.to_lowercase();
            let reps = if focus_terms.iter().any(|w| lk.contains(w)) { args.nn_focus_weight.max(1) } else { 1 };
            for _ in 0..reps { new_samples.extend(s.iter().cloned().map(&scale_sample)); }
        }
        eprintln!("dagger round {}/{}: +{} samples (total {})", round + 1, args.nn_dagger_rounds, new_samples.len(), samples.len() + new_samples.len());
        samples.extend(new_samples);
        let ep = (args.nn_epochs / rounds).max(6);
        if !fit_weather_speed && !fit_traffic {
            train_mlp(&mut policy, &samples, ep, args.nn_lr, args.seed ^ (0x9e37 + round as u64), true, args.nn_freeze_hidden);
        }
    }
    if fit_weather_speed {
        let mut base_policy = policy.clone();
        base_policy.weather_speed_weights.clear();
        base_policy.pace_fixed = Some(0.0);
        let (mut rf, mut sf) = (Vec::new(), Vec::new());
        for sm in &samples {
            let speed = base_policy.controls_for(&sm.x).1;
            let target = sm.y[1] * 150.0;
            if speed <= 20.0 || target <= 20.0 || speed >= 187.0 || target >= 187.0 { continue; }
            let factor = (target / speed).clamp(0.2, 1.5);
            let rain = sm.x.get(796).copied().unwrap_or(0.0);
            let snow = sm.x.get(804).copied().unwrap_or(0.0);
            if rain > 0.5 { rf.push(factor - 1.0); }
            if snow > 0.5 { sf.push(factor - 1.0); }
        }
        let median = |v: &mut Vec<f64>| -> f64 {
            if v.is_empty() { return 0.0; }
            v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            v[v.len() / 2]
        };
        let wr = median(&mut rf);
        let ws = median(&mut sf);
        let (nr, ns) = (rf.len(), sf.len());
        let mut w = vec![0.0; 16];
        w[0] = wr;
        w[8] = ws;
        policy.weather_speed_weights = w;
        eprintln!("fitted weather speed factors: rain {:.4} (n={}) snow {:.4} (n={})", 1.0 + wr, nr, 1.0 + ws, ns);
    }
    if fit_traffic {
        fit_traffic_branch(&mut policy, &samples, 40, 0.01);
    }
    {
        let (mut es, mut ev) = (0.0, 0.0);
        let ncheck = samples.len().min(2000);
        for s in samples.iter().take(ncheck) {
            let p = policy.controls_for(&s.x);
            es += (p.0 / NEURAL_STEER_LIMIT - s.y[0]).abs();
            ev += (p.1 / 150.0 - s.y[1]).abs();
        }
        eprintln!("train MAE ({} samples): steer {:.3} target_speed {:.3}", ncheck, es / ncheck as f64, ev / ncheck as f64);
    }
    let out: PathBuf = args.nn_out.clone().unwrap_or_else(|| PathBuf::from("ai-lab-out/neural.json"));
    if let Some(parent) = out.parent() { let _ = std::fs::create_dir_all(parent); }
    std::fs::write(&out, serde_json::to_string_pretty(&policy).unwrap()).expect("write neural policy");
    eprintln!("wrote {} ({} dims, {} weights, {} biases)", out.display(), policy.dims.len(), policy.weights.len(), policy.biases.len());
    if fit_traffic {
        return;
    }

    // Evaluate the new policy on the same tracks with a fresh run (single-truck if --single).
    let results: Vec<_> = pool.install(|| wjobs.par_iter().map(|(pod, level, key, weather)| {
        let tmpl = match build_template_weather(args, pod, level, *weather) {
            Ok(t) => t,
            Err(e) => return crate::TrackResult { track: key.clone(), status: "error".into(), error: Some(e), failure: "load error".into(), ..Default::default() },
        };
        let tuning = profiles.profiles.get(key).cloned().unwrap_or_else(|| args.tune.clone());
        let mut init = tmpl.init.clone();
        apply_tuning(&mut init, &tuning);
        init.ai_neural = Some(policy.clone());
        if args.single && init.trucks.len() > 1 { init.trucks.truncate(1); }
        let t0 = std::time::Instant::now();
        let sim = if args.perturb > 0.0 { simulate_perturbed(init, args.max_seconds, None, crate::Perturb::for_track(args, key, 0)) } else { simulate(init, args.max_seconds, None) };
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        result_from_sim(&tmpl, &tuning, args, sim, ms)
    }).collect());
    let meta = RunMeta { label: "neural".into(), ai_speed: args.ai_speed, rules: args.rules.clone(), difficulty: args.difficulty, weather: args.weather, max_seconds: args.max_seconds, laps: args.laps, tuning: args.tune.clone(), timestamp: now_stamp() };
    let out_run = summarize(meta, results);
    if let Some(p) = args.out.parent() { let _ = std::fs::create_dir_all(p); }
    if let Some(p) = &args.nn_out {
        let _ = p;
    }
    let eval_path = args.out.with_file_name("neural_eval.json");
    std::fs::write(&eval_path, serde_json::to_string_pretty(&out_run).unwrap()).expect("write eval");
    eprintln!("neural eval: {}/{} tracks ({}%)  truck0 finish mean {:.1}s median {:.1}s wins {}  all-trucks {:.1}%  ({})", out_run.finished, out_run.results.len(), out_run.completion_rate * 100.0, out_run.mean_finish_s, out_run.median_finish_s, out_run.wins, out_run.all_finished_avg * 100.0, eval_path.display());
}


fn score_run(sr: &crate::SimResult) -> f64 {
    let n = sr.stats.len().max(1) as f64;
    let fin = sr.stats.iter().filter(|t| t.finished).count();
    let fin_frac = fin as f64 / n;
    let all = fin == sr.stats.len();
    let mean_prog = sr.progress.iter().sum::<f64>() / n;
    let finish_times: Vec<f64> = sr.stats.iter().filter(|t| t.finished && t.race_time > 0.0).map(|t| t.race_time).collect();
    let mean_time = if !finish_times.is_empty() { finish_times.iter().sum::<f64>() / finish_times.len() as f64 } else { 600.0 };
    let best_time = finish_times.iter().copied().fold(f64::INFINITY, f64::min);
    let worst_time = finish_times.iter().copied().fold(0.0f64, f64::max);
    let bad: f64 = sr.stats.iter().map(|t| t.missed_events as f64 * 35.0 + t.heli_events as f64 * 70.0 + t.stuck_s * 0.8 + t.air_s * 0.03).sum();
    if all {
        // Primary objective: finish time (lower better); also reward the best truck and penalize the worst.
        2_000_000.0 + (600.0 - mean_time) * 100.0 + (600.0 - best_time) * 40.0 - (worst_time / 100.0) * 10.0 - bad
    } else {
        500_000.0 * fin_frac + 200_000.0 * mean_prog - mean_time * 100.0 - bad
    }
}

fn eval_policy_score(args: &Args, tmpl: &crate::TrackTemplate, key: &str, tuning: &crate::Tuning, policy: &NeuralPolicy) -> f64 {
    let mut init = tmpl.init.clone();
    apply_tuning(&mut init, tuning);
    init.ai_neural = Some(policy.clone());
    if args.single && init.trucks.len() > 1 { init.trucks.truncate(1); }
    let scale = if args.perturb > 0.0 { args.perturb } else { 0.5 };
    let mut total = match simulate(init.clone(), args.max_seconds, None) { Ok(r) => score_run(&r), Err(_) => 0.0 };
    for extra in [101u64, 202] {
        let p = Some(crate::Perturb { scale, seed: (args.seed ^ crate::fnv(key) ^ extra.wrapping_mul(0x9e3779b97f4a7c15)).max(1), every: 300 });
        if let Ok(r) = simulate_perturbed(init.clone(), args.max_seconds, None, p) { total += score_run(&r); }
    }
    total
}

fn train_per_track(args: &Args) {
    let profiles = args.profiles.as_ref().map(|p| load_profiles(p)).unwrap_or_default();
    let jobs = selected_jobs(args);
    let workers = if args.workers > 0 { args.workers } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) };
    let pool = rayon::ThreadPoolBuilder::new().num_threads(workers).build().expect("thread pool");
    let started = std::time::Instant::now();
    eprintln!("ai-lab train-nn per-track: {} tracks, {} epochs, {} workers", jobs.len(), args.nn_epochs, workers);
    let done = std::sync::atomic::AtomicUsize::new(0);
    let out: Vec<(String, NeuralPolicy, bool, f64)> = pool.install(|| jobs.par_iter().map(|(pod, level, key)| {
        let tmpl = match build_template(args, pod, level) {
            Ok(t) => t,
            Err(e) => { eprintln!("{key}: build error {e}"); return (key.clone(), NeuralPolicy::default(), false, 0.0); }
        };
        let tuning = profiles.profiles.get(key).cloned().unwrap_or_else(|| args.tune.clone());
        let mut init = tmpl.init.clone();
        apply_tuning(&mut init, &tuning);
        if args.single && init.trucks.len() > 1 { init.trucks.truncate(1); }
        let (sim, samples) = match simulate_collect(init, args.max_seconds, args.nn_every, args.nn_samples, crate::Perturb::for_track(args, key, 0)) {
            Ok(v) => v,
            Err(e) => { eprintln!("{key}: {e}"); return (key.clone(), NeuralPolicy::default(), false, 0.0); }
        };
        if samples.is_empty() { return (key.clone(), NeuralPolicy::default(), false, 0.0); }
        let input_dim = samples[0].x.len();
        if samples.iter().any(|s| s.x.len() != input_dim) { return (key.clone(), NeuralPolicy::default(), false, 0.0); }
        let mut dims = vec![input_dim];
        dims.extend(args.nn_hidden.iter().copied().filter(|&h| h > 0));
        dims.push(NEURAL_OUTPUTS);
        let mut samples = samples;
        let mut best: Option<(NeuralPolicy, f64)> = None;
        // Seed with a short provisional clone, then let it drive and ask the teacher what to do from the states
        // it actually reaches (DAgger). Alternating clean and perturbed rounds teaches recovery.
        if args.nn_dagger_rounds > 0 {
            let mut student = NeuralPolicy::new(dims.clone(), args.seed ^ crate::fnv(key) ^ 0xd6a6);
            train_mlp(&mut student, &samples, (args.nn_epochs / 3).max(20), 3e-3, args.seed ^ 0x51ed, false, false);
            for round in 0..args.nn_dagger_rounds {
                let mut init = tmpl.init.clone();
                apply_tuning(&mut init, &tuning);
                if args.single && init.trucks.len() > 1 { init.trucks.truncate(1); }
                init.ai_neural = Some(student.clone());
                init.ai_neural_teacher = true;
                let scale = if round % 2 == 0 { args.perturb } else { args.perturb.max(0.5) };
                let p = Some(crate::Perturb { scale, seed: (args.seed ^ crate::fnv(key) ^ (round as u64 + 1).wrapping_mul(0x9e3779b97f4a7c15)).max(1), every: 300 });
                if let Ok((_, extra)) = simulate_collect(init, args.max_seconds, args.nn_every, args.nn_samples.min(1200), p) {
                    samples.extend(extra);
                }
                train_mlp(&mut student, &samples, (args.nn_epochs / 2).max(30), 2e-3, args.seed ^ (0x9e37 + round as u64), false, false);
            }
        }
        for ci in 0..args.nn_candidates.max(1) {
            let seed = args.seed ^ crate::fnv(key) ^ ((samples.len() as u64) << 32) ^ (ci as u64).wrapping_mul(0x9e3779b9);
            let mut policy = NeuralPolicy::new(dims.clone(), seed);
            train_mlp(&mut policy, &samples, args.nn_epochs.max(1), 3e-3, seed, false, false);
            for damp in [0.0, 0.02, 0.04, 0.06] {
                let mut cand = policy.clone();
                cand.yaw_damp = damp;
                cand.steer_slew = 0.0;
                let score = eval_policy_score(args, &tmpl, key, &tuning, &cand);
                if best.as_ref().is_none_or(|(_, b)| score > *b) {
                    best = Some((cand, score));
                }
            }
        }
        let best_score = best.as_ref().map_or(0.0, |b| b.1);
        let policy = best.map(|(p, _)| p).unwrap_or_default();
        {
            let (mut es, mut ev) = (0.0, 0.0);
            let n = samples.len().min(2000);
            for sm in samples.iter().take(n) {
                let p = policy.controls_for(&sm.x);
                es += (p.0 / NEURAL_STEER_LIMIT - sm.y[0]).abs();
                ev += (p.1 / 150.0 - sm.y[1]).abs();
            }
            eprintln!("  {key}: samples {} train MAE steer {:.3} speed {:.3} (best score {:.0})", samples.len(), es / n.max(1) as f64, ev / n.max(1) as f64, best_score);
            if samples.first().is_some_and(|s| s.x.len() >= 24) {
                let mut bins = vec![(0usize, 0.0f64, 0.0f64); 20];
                for sm in &samples {
                    let seg = (sm.x[20] * 20.0).floor().clamp(0.0, 19.0) as usize;
                    let p = policy.controls_for(&sm.x);
                    bins[seg].0 += 1;
                    bins[seg].1 += (p.0 / NEURAL_STEER_LIMIT - sm.y[0]).abs();
                    bins[seg].2 += (p.1 / 150.0 - sm.y[1]).abs();
                }
                let mut bs: Vec<(usize, usize, f64, f64)> = bins.iter().enumerate().filter(|(_, b)| b.0 > 0).map(|(i, b)| (i, b.0, b.1 / b.0 as f64, b.2 / b.0 as f64)).collect();
                bs.sort_by(|a, b| b.3.partial_cmp(&a.3).unwrap_or(std::cmp::Ordering::Equal));
                let desc: Vec<String> = bs.iter().take(4).map(|(i, n, st, sp)| format!("b{:02}({}): st{:.3} sp{:.3}", i, n, st, sp)).collect();
                eprintln!("    worst speed-error bins: {}", desc.join(", "));
            }
        }
        let ok = sim.stats.iter().any(|t| t.finished);
        let mph = { let f: Vec<f64> = sim.stats.iter().filter(|t| t.finished).map(|t| t.avg_mph).collect(); if f.is_empty() { 0.0 } else { f.iter().sum::<f64>() / f.len() as f64 } };
        let k = done.fetch_add(1, Ordering::Relaxed) + 1;
        if k % 10 == 0 || k == jobs.len() { eprintln!("  trained {k}/{} ({:.0}s)", jobs.len(), started.elapsed().as_secs_f64()); }
        (key.clone(), policy, ok, mph)
    }).collect());
    let mut map = std::collections::BTreeMap::new();
    let mut teacher_ok = 0usize;
    for (key, p, ok, _) in &out {
        if p.valid() { map.insert(key.clone(), p.clone()); }
        if *ok { teacher_ok += 1; }
    }
    let out_path: PathBuf = args.nn_out.clone().unwrap_or_else(|| PathBuf::from("ai-lab-out/neural_tracks.json"));
    if let Some(parent) = out_path.parent() { let _ = std::fs::create_dir_all(parent); }
    let book = serde_json::json!({ "policies": map });
    std::fs::write(&out_path, serde_json::to_string(&book).unwrap()).expect("write neural book");
    eprintln!("wrote {} ({} policies, {} tracks had a finishing teacher) in {:.1}s", out_path.display(), map.len(), teacher_ok, started.elapsed().as_secs_f64());

    // Evaluate each policy on its own track (with the requested perturbation).
    let policies = map;
    let results: Vec<_> = pool.install(|| jobs.par_iter().map(|(pod, level, key)| {
        let tmpl = match build_template(args, pod, level) {
            Ok(t) => t,
            Err(e) => return crate::TrackResult { track: key.clone(), status: "error".into(), error: Some(e), failure: "load error".into(), ..Default::default() },
        };
        let tuning = profiles.profiles.get(key).cloned().unwrap_or_else(|| args.tune.clone());
        let mut init = tmpl.init.clone();
        apply_tuning(&mut init, &tuning);
        init.ai_neural = policies.get(key).cloned();
        if args.single && init.trucks.len() > 1 { init.trucks.truncate(1); }
        let t0 = std::time::Instant::now();
        let p = crate::Perturb::for_track(args, key, 0);
        let sim = if p.is_some() { simulate_perturbed(init, args.max_seconds, None, p) } else { simulate(init, args.max_seconds, None) };
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        result_from_sim(&tmpl, &tuning, args, sim, ms)
    }).collect());
    let meta = RunMeta { label: "neural-per-track".into(), ai_speed: args.ai_speed, rules: args.rules.clone(), difficulty: args.difficulty, weather: args.weather, max_seconds: args.max_seconds, laps: args.laps, tuning: args.tune.clone(), timestamp: now_stamp() };
    let out_run = summarize(meta, results);
    let eval_path = args.out.with_extension("eval.json");
    if let Some(parent) = eval_path.parent() { let _ = std::fs::create_dir_all(parent); }
    std::fs::write(&eval_path, serde_json::to_string_pretty(&out_run).unwrap()).expect("write eval");
    eprintln!("neural per-track eval: {}/{} tracks ({}%)  mean {:.1} mph  all-trucks {:.1}%  ({})", out_run.finished, out_run.results.len(), out_run.completion_rate * 100.0, out_run.mean_mph, out_run.all_finished_avg * 100.0, eval_path.display());
}
