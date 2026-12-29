#!/usr/bin/env python3
"""Render a self-contained tuning-parameters & timing page from ai-lab profiles.

Usage: python3 crates/ai-lab/plot_tuning.py ai-lab-out/profiles_single.json ai-lab-out/profiles_multi.json ai-lab-out/tuning_parameters.html
"""
import json
import math
import statistics
import sys
from collections import Counter
from html import escape


def hist_svg(vals, lo=None, hi=None, bins=14, color="#5aa9ff", unit=""):
    if not vals:
        return "<div class='sub'>no values</div>"
    lo = min(vals) if lo is None else lo
    hi = max(vals) if hi is None else hi
    if hi <= lo:
        hi = lo + 1
    counts = [0] * bins
    for v in vals:
        b = min(bins - 1, max(0, int((v - lo) / (hi - lo) * bins)))
        counts[b] += 1
    mx = max(counts) or 1
    W, H, padL, padB, padT = 360, 130, 34, 22, 8
    iw, ih = W - padL - 8, H - padB - padT
    bw = iw / bins
    s = [f'<svg viewBox="0 0 {W} {H}" style="width:100%;height:auto;display:block">']
    for k in range(4):
        y = padT + ih - ih * k / 3
        s.append(f'<line x1="{padL}" x2="{W-8}" y1="{y:.1f}" y2="{y:.1f}" stroke="#223052"/>')
        s.append(f'<text x="{padL-4}" y="{y+4:.1f}" text-anchor="end" font-size="9" fill="#8fa0c4">{round(mx*k/3)}</text>')
    for i, c in enumerate(counts):
        h = ih * c / mx
        x = padL + i * bw
        s.append(f'<rect x="{x+1:.1f}" y="{padT+ih-h:.1f}" width="{bw-2:.1f}" height="{h:.1f}" rx="2" fill="{color}" opacity="0.85"><title>{lo+(hi-lo)*i/bins:.2f}..{lo+(hi-lo)*(i+1)/bins:.2f} {unit}: {c}</title></rect>')
    for k in range(3):
        v = lo + (hi - lo) * k / 2
        x = padL + iw * k / 2
        s.append(f'<text x="{x:.1f}" y="{H-6}" text-anchor="middle" font-size="9" fill="#8fa0c4">{v:.2f}</text>')
    s.append("</svg>")
    return "".join(s)


def bars_svg(pairs, color="#38d996"):
    mx = max((v for _, v in pairs), default=1) or 1
    rows = []
    for k, v in pairs:
        w = max(1, round(v / mx * 100))
        rows.append(f"<div class='barrow'><span class='barlab'>{escape(k)}</span><span class='bartrack'><span class='barfill' style='width:{w}%;background:{color}'></span></span><span class='barn'>{v}</span></div>")
    return "".join(rows)


def main():
    single_path, multi_path, out_path = sys.argv[1], sys.argv[2], sys.argv[3]
    ps = json.load(open(single_path))["profiles"]
    pm = json.load(open(multi_path))["profiles"]
    # example profile for farmroad129 from single
    ex_track = "farmroad129/FARMROAD.SIT"
    ex = ps.get(ex_track, next(iter(ps.values())))
    ex_show = {k: v for k, v in ex.items() if v is not None}
    if "segmentPace" in ex_show and len(ex_show["segmentPace"]) > 14:
        ex_show["segmentPace"] = ex_show["segmentPace"][:12] + ["..."]
    ex_json = json.dumps(ex_show, indent=2)

    az = ps.get("ArizonaDreaming/ARIZONAD.SIT", {})
    az_pace = az.get("segmentPace") or []
    pace_bars = ""
    if az_pace:
        mxv = max(az_pace); mnv = min(az_pace)
        W, H = 720, 120
        n = len(az_pace)
        bw = (W - 20) / n
        cols = []
        for i, v in enumerate(az_pace):
            h = 10 + (v - mnv) / max(1e-6, mxv - mnv) * 70
            x = 10 + i * bw
            cols.append(f'<rect x="{x:.1f}" y="{H-24-h:.1f}" width="{bw*0.82:.1f}" height="{h:.1f}" fill="#ffb14a" opacity=".85"><title>seg {i}: {v:.3f}</title></rect>')
        pace_bars = f'<svg viewBox="0 0 {W} {H}" style="width:100%;height:auto">{"".join(cols)}<text x="10" y="{H-6}" font-size="10" fill="#8fa0c4">ArizonaDreaming segmentPace ({n} segments, {mnv:.2f}..{mxv:.2f})</text></svg>'

    def collect(p, key):
        return [float(v[key]) for v in p.values() if v.get(key) is not None]

    stacks = Counter()
    for v in pm.values():
        if v.get("extraDrivers") is False:
            stack = "plain autopilot"
        else:
            parts = []
            if v.get("useControl") is not False: parts.append("control")
            if v.get("useRecovery") is not False: parts.append("recovery")
            if v.get("usePace") is not False: parts.append("pace")
            stack = "+".join(parts) or "plain"
            if v.get("paceLearn") is False and v.get("usePace") is not False:
                stack += " (fixed pace)"
        stacks[stack] += 1

    keys = ["paceScale", "paceFloor", "paceDrop", "paceGain", "yawDamp", "slipGain", "slipEase", "slipOk", "oversteer", "avoidSteer", "avoidLookS", "avoidMarginFt", "avoidEase", "avoidCloseShare", "avoidHalfWidthFt"]
    ranges = {
        "paceScale": "0.55–1.08 (initial target speed multiplier)",
        "paceFloor": "0.20–0.86 (lowest learned factor)",
        "paceDrop": "0.71–0.99 (factor on incident)",
        "paceGain": "0.00–0.06 (recovery per clean segment)",
        "yawDamp": "0.00–0.16 (weave damping)",
        "slipGain": "0.40–2.2 (counter-steer gain)",
        "slipEase": "0.00–0.8 (throttle cut on slide)",
        "slipOk": "0.06–0.34 (allowed slip before catch)",
        "oversteer": "1.2–2.6 (drift threshold)",
        "avoidSteer": "0.25–0.45 (obstacle steering)",
        "avoidLookS": "1.2–3.3 (look-ahead seconds)",
        "avoidMarginFt": "3–12 ft obstacle margin",
        "avoidEase": "0.35–0.9 throttle ease near obstacle",
        "avoidCloseShare": "0.25–0.70 near share before easing",
        "avoidHalfWidthFt": "4–9 ft truck half-width in avoid",
    }
    cards = []
    for k in keys:
        vals = collect(pm, k)
        if not vals:
            continue
        med = statistics.median(vals)
        cards.append(f'''<div class="pcard"><div class="pname">{k}</div><div class="pdesc">{ranges[k]}</div>{hist_svg(vals)}<div class="pstat">set on {len(vals)}/78 tracks · median {med:.2f} · range {min(vals):.2f}–{max(vals):.2f}</div></div>''')

    seg_lens = [len(v.get("segmentPace", [])) for v in pm.values() if v.get("segmentPace")]
    seg_txt = f"{min(seg_lens)} / {int(statistics.median(seg_lens))} / {max(seg_lens)}" if seg_lens else "0"
    profile_bytes = len(open(multi_path).read())
    ex_single_bytes = len(json.dumps(ex, indent=2))

    rows_html = []
    for name, label in [("single", "Single truck (1 AI)"), ("multi", "Multi (8 AI trucks)")]:
        for trials, note in [(100, "one typical track, 10-worker batch")]:
            pass
    timing_rows = [
        ("Single truck, 1 track, 100 trials", "1.7 s wall · 11.8 s CPU", "0.12 s CPU / rollout · 10 workers"),
        ("8-truck race, 1 track, 100 trials (farmroad129)", "8.5 s wall · 55.0 s CPU", "0.55 s CPU / rollout · 10 workers"),
        ("Full set, single, 150 trials/track (11,700 rollouts)", "128 s wall", "~1.6 s wall amortized per track"),
        ("Full set, multi, 100 trials/track (7,800 rollouts)", "442 s wall", "~5.7 s wall amortized per track"),
        ("Slow track targeted, multi, 300 trials (Toys)", "73 s wall", "1.99 s CPU / rollout, 8-truck long race"),
        ("5 slow tracks targeted, multi, 300 trials each", "85 s wall", "~0.55 s CPU / rollout average"),
    ]

    trows = "".join(f"<tr><td>{escape(a)}</td><td>{escape(b)}</td><td>{escape(c)}</td></tr>" for a, b, c in timing_rows)

    html = f'''<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>ai-lab tuning parameters & timing</title>
<style>
:root{{--bg:#080c18;--panel:#111a2e;--panel2:#18233c;--ink:#e8eefc;--muted:#8fa0c4;--line:#223052;--blue:#5aa9ff;--green:#38d996;--amber:#ffb14a}}
*{{box-sizing:border-box}}body{{margin:0;background:radial-gradient(circle at 15% 0%,#13203c,#080c18 55%);color:var(--ink);font-family:"Avenir Next","Segoe UI",system-ui,sans-serif}}
header{{padding:24px 28px 8px}}h1{{margin:0;font-size:24px}}.sub{{color:var(--muted);font-size:13px}}
.wrap{{padding:8px 24px 40px;display:grid;gap:16px}}
.kpis{{display:grid;grid-template-columns:repeat(auto-fit,minmax(190px,1fr));gap:12px}}
.kpi{{background:var(--panel);border:1px solid var(--line);border-radius:14px;padding:12px 14px}}.kpi .lab{{font-size:11px;text-transform:uppercase;letter-spacing:.1em;color:var(--muted)}}.kpi .val{{font-size:26px;font-weight:700;margin-top:3px}}
.panel{{background:var(--panel);border:1px solid var(--line);border-radius:16px;padding:14px 16px;min-width:0}}
.panel h2{{margin:0 0 8px;font-size:15px;color:#cfdcff}}.panel .desc{{color:var(--muted);font-size:12px;margin-bottom:10px}}
table{{width:100%;border-collapse:collapse;font-size:12.5px}}th{{text-align:left;color:var(--muted);padding:6px;border-bottom:1px solid var(--line)}}td{{padding:6px;border-bottom:1px solid #1a2540}}
.pgrid{{display:grid;grid-template-columns:repeat(auto-fill,minmax(320px,1fr));gap:12px}}
.pcard{{background:var(--panel2);border:1px solid var(--line);border-radius:12px;padding:10px 12px}}
.pname{{font-family:ui-monospace,Menlo,monospace;font-size:13px;color:#ffd166;font-weight:700}}.pdesc{{font-size:11.5px;color:var(--muted);margin:2px 0 4px}}.pstat{{font-size:11px;color:#b8c6e6}}
.barrow{{display:grid;grid-template-columns:210px 1fr 36px;gap:8px;align-items:center;margin:5px 0;font-size:12px}}
.bartrack{{height:12px;background:var(--panel2);border-radius:6px;overflow:hidden}}.barfill{{display:block;height:100%;border-radius:6px}}.barn{{text-align:right;color:var(--muted)}}
.code{{background:#0b1224;border:1px solid #263455;border-radius:10px;padding:12px 14px;font-family:ui-monospace,Menlo,monospace;font-size:12px;line-height:1.5;overflow:auto;max-height:420px;white-space:pre;color:#cfe0ff}}
.grid2{{display:grid;grid-template-columns:1.1fr .9fr;gap:16px}}@media(max-width:1050px){{.grid2{{grid-template-columns:1fr}}}}
.pill{{display:inline-block;background:#1d2b4a;border:1px solid #36507f;border-radius:99px;padding:2px 8px;font-size:11px;color:#bcd2ff;margin:2px}}
</style></head><body>
<header><h1>ai-lab tuning parameters, profiles & timing</h1><div class="sub">What the search changes, what a saved profile looks like, and how long a track takes to tune</div></header>
<div class="wrap">
<div class="kpis">
  <div class="kpi"><div class="lab">Single-truck tune</div><div class="val">1.7 s</div><div class="sub">1 track, 100 rollouts, 10 workers (0.12 s CPU each)</div></div>
  <div class="kpi"><div class="lab">8-truck tune</div><div class="val">8.5 s</div><div class="sub">1 track, 100 rollouts, 10 workers (0.55 s CPU each)</div></div>
  <div class="kpi"><div class="lab">Full 78-track pass</div><div class="val">128 s / 442 s</div><div class="sub">single 150 trials / multi 100 trials wall time</div></div>
  <div class="kpi"><div class="lab">Profile size</div><div class="val">{profile_bytes/1024:.0f} KB</div><div class="sub">all 78 tracks · segmentPace lengths {seg_txt} (min/median/max)</div></div>
</div>

<div class="grid2">
  <div class="panel"><h2>Tuning time per track (measured on this machine, 10 workers)</h2>
    <div class="desc">A rollout is one full race simulation: build is reused as a session-init template, so timing is session stepping only (plus cheap init clone).</div>
    <table><thead><tr><th>experiment</th><th>wall / CPU</th><th>per rollout</th></tr></thead><tbody>{trows}</tbody></table>
    <div class="desc" style="margin-top:8px">Full-set wall time is total wall time with tracks run concurrently on 10 cores: 128 s for 78 tracks × 150 single rollouts = 1.64 s amortized per track; 442 s for 78 × 100 8-truck rollouts = 5.67 s amortized per track. A single track uses all cores across its candidate batch.</div>
  </div>
  <div class="panel"><h2>Driver-stack choices found by search (multi profiles)</h2>
    <div class="desc">Each profile toggles the extra layers: control (weave/slide/avoid), recovery, pace (online learning or fixed profile).</div>
    {bars_svg(stacks.most_common(), "#38d996")}
    <div class="desc" style="margin-top:8px">A saved profile is small: a per-segment pace array plus ~20 scalar figures and 4 booleans. Example JSON (farmroad129, single) is {ex_single_bytes} bytes.</div>
  </div>
</div>

<div class="panel"><h2>Example profile: farmroad129 / FARMROAD.SIT (single-truck tuned)</h2>
  <div class="desc">Fields with null values are omitted. <span class="pill">duration</span> is always the race clock; <span class="pill">segmentPace</span> is one float per course segment (the learned target-speed profile).</div>
  <pre class="code">{escape(ex_json)}</pre>
  <div class="desc" style="margin-top:8px">ArizonaDreaming segmentPace profile (single tuned, 44 segments):</div>
  {pace_bars}
</div>

<div class="panel"><h2>All tuning parameters and their distributions across the 78 final profiles</h2>
  <div class="desc">Search starts with random global configs (phase 1) then mutates the best genome (global figures + 1–3 segmentPace entries, guided by where the truck lost time/needed rescue). Multi mode adds a field-completion bonus (3000 points for all 8 trucks).</div>
  <div class="pgrid">{"".join(cards)}</div>
</div>

<div class="panel"><h2>What is in a profile file</h2>
  <div class="desc">JSON object keyed by track name; each entry is read into <code>SessionInit.ai_tuning</code>. The simulation itself stays untouched by default (absent tuning = game figures).</div>
  <pre class="code">{{ "profiles": {{ "track/LEVEL.SIT": {{ "paceScale": 0.95, "segmentPace": [1.05, 1.09, ...], "paceLearn": false,
    "extraDrivers": true, "useControl": true, "useRecovery": true, "usePace": true,
    "yawDamp": 0.02, "slipOk": 0.13, "slipGain": 1.75, "slipEase": 0.27, "oversteer": 1.85, "slipFull": 0.55,
    "avoidSteer": 0.28, "avoidLookS": 2.57, "avoidMarginFt": 7.4, "avoidCloseShare": 0.55, "avoidEase": 0.64, "avoidHalfWidthFt": 5.8 }} }} }}</pre>
</div>
</div></body></html>'''
    open(out_path, "w").write(html)
    print(f"wrote {out_path} ({len(html)} bytes)")


if __name__ == "__main__":
    main()
