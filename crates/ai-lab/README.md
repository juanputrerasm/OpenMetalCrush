# ai-lab: headless AI racing lab

Runs OpenMetalCrush's race simulation (`omc-sim` + `omc-assets`) with no window, renderer or GPU. It mounts the
MTM2 install and an add-on POD, builds the track, runs the computer trucks, and scores completion and speed.

## Commands

Run from the OpenMetalCrush repository root (`../MTM2` is the default install and `../MTM2/offlineraceabletracks`
the default track folder):

```sh
cargo run --release -p ai-lab -- list
cargo run --release -p ai-lab -- inspect --only ArizonaDreaming
cargo run --release -p ai-lab -- run --single --profiles ai-lab-out/profiles_single.json
cargo run --release -p ai-lab -- run --profiles ai-lab-out/profiles_multi.json
cargo run --release -p ai-lab -- trace --only farmroad129 --truck 0 --max-seconds 200
cargo run --release -p ai-lab -- export --single --profiles ai-lab-out/profiles_single.json --only ArizonaDreaming --out ai-lab-out/arizona_dreaming.json
python3 crates/ai-lab/plot_case.py ai-lab-out/arizona_dreaming.json ai-lab-out/arizona_dreaming_case.html
python3 crates/ai-lab/plot_tuning.py ai-lab-out/profiles_single.json ai-lab-out/profiles_multi.json ai-lab-out/tuning_parameters.html
cargo run --release -p ai-lab -- tune --single --trials 120 --profiles-out ai-lab-out/profiles_single.json
cargo run --release -p ai-lab -- tune --trials 60 --profiles ai-lab-out/profiles_single.json --profiles-out ai-lab-out/profiles_multi.json
cargo run --release -p ai-lab -- report --out ai-lab-out/results_multi.json --history ai-lab-out/history_final.jsonl
python3 crates/ai-lab/make_history.py --out ai-lab-out/history_final.jsonl "baseline multi=ai-lab-out/baseline_multi_final.json" "tuned multi final=ai-lab-out/results_multi.json"
```

`run` writes `ai-lab-out/results.json` and a self-contained dashboard (completion rate, speed in MPH, failure
classes, failure fingerprints, speed vs length, history, per-track table and tiles).

## Neural policies and mixed-policy races

The embedded release snapshots live in `crates/openmetalcrush/assets/nn_versions/` (`NN1_attention_start.json` through `NN8_traffic_selector_v2.json`). The in-game default is **`<Hash it up>`** (NN3/NN7/NN8 chosen per computer truck from its model file name); **`<Best>`** / the legacy `latest` alias resolves to **NN8 Traffic Selector v2** (`NN8_traffic_selector_v2.json`). Naming computer trucks after their NN nicknames is a separate option that is off by default and applies only in `<Hash it up>` mode.

`--nn <policy.json>` drives all computer trucks with a `NeuralPolicy` (or a per-track `policies` map).
`--nn-mask player|cpu|both` limits it to a subset of trucks; the remaining trucks use the stock/tuned driver.
For per-truck versions use a lineup (entries are `count=policy`, comma-separated; `stock` is the classic
autopilot, a path is any NeuralPolicy JSON, and `--profiles` still tunes the stock slots):

```sh
# 4 stock trucks vs 4 current neural trucks
target/release/ai-lab run --nn-lineup "4=stock,4=ai-lab-out/nn_single_attn_weather.json" --out ai-lab-out/results.json
# 4-way mixed field (two trucks per driver)
target/release/ai-lab run --nn-lineup "2=stock,2=ai-lab-out/nn_attn.json,2=ai-lab-out/nn_single_attn_setup_pace.json,2=ai-lab-out/nn_single_attn_weather.json" --out ai-lab-out/results.json
```

Each truck in `all` carries its `policy` label plus `contacts`/`bumps`/`hits` counts. Each race result also has a
`contacts` list of truck-truck contact episodes recorded by `omc-sim` (`TruckContactEvent`): pair, start/end time,
duration, peak closing speed, peak force, impulse, hull/wheel flags and position. A **bump** is a contact episode with
peak closing speed below 12 ft/s, a **hit** at or above 12 ft/s; episodes stay open across gaps up to 0.25 s.
`ai-lab-out/collisions/make_report.py` builds the contact/mixed-policy XY report (`report.html`) from `v_*.json`.

## Tuning model

The tuning lives in `SessionInit.ai_tuning` (`omc-sim/src/cpu_pace.rs`), absent for normal game sessions:

- `segmentPace`: a per-course-segment multiplier on the autopilot target speed (the learned racing line pace).
- pace learning and control figures: floor/drop/gain, slip/yaw/oversteer figures, obstacle avoidance figures.
- `useControl`, `useRecovery`, `usePace` (and `extraDrivers: false`): which computer-driver layers run.

`ai-lab tune` runs parallel batches of rollouts per track, scores completion first and average MPH second, and
mutates both global figures and the per-segment pace profile. Profiles are JSON keyed by track name.

## Telemetry and failure classes

Each failed run is classified from its telemetry: missed checkpoint, missed + rescue, needed rescue, repeated
rescue, stuck/flipped, bypassed gate/lost, slow/timeout, never started. The dashboard groups them so a fix can
target a whole class.
