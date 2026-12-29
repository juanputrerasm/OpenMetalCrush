#!/usr/bin/env python3
"""Build the stock-track transfer-setting comparison report from ai-lab result JSONs.

Usage: python3 crates/ai-lab/plot_stock_transfer.py ai-lab-out ai-lab-out/stock_transfer_report.html
Expects stock_transfer_{single,multi}_{600..2000}.json in the output directory.
"""
import json
import os
import statistics
import sys
from collections import Counter
from html import escape

TRANSFERS = list(range(600, 2001, 100))
MODES = [("single", "Single truck", "#5aa9ff"), ("multi", "8-truck race (truck 0)", "#38d996")]
MODE_SHORT = {"single": "Single", "multi": "Multi (8 trucks)"}


def load_runs(dirpath):
    data = {}
    for mode, _, _ in MODES:
        data[mode] = {}
        for v in TRANSFERS:
            path = os.path.join(dirpath, f"stock_transfer_{mode}_{v}.json")
            if not os.path.exists(path):
                raise SystemExit(f"missing {path}")
            data[mode][v] = json.load(open(path))
    return data


def track_map(run):
    return {r["track"]: r for r in run.get("results", [])}


def is_summit(track):
    return track.split("/")[-1].upper().startswith("SUMMIT")


def finish_map(run):
    return {r["track"]: r for r in run.get("results", []) if r.get("status") == "finished"}


def fmt(x, d=1, prefix=""):
    return "—" if x is None else f"{x:{prefix}.{d}f}"


def lerp_rgb(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def heat_color(pct, limit):
    t = max(-1.0, min(1.0, pct / limit)) if limit else 0.0
    base = (27, 41, 66)
    fast = (43, 182, 115)
    slow = (229, 72, 77)
    if t >= 0:
        rgb = lerp_rgb(base, slow, t)
    else:
        rgb = lerp_rgb(base, fast, -t)
    return f"rgb({rgb[0]},{rgb[1]},{rgb[2]})"


def stats_for(runs, tracks):
    out = {}
    for v in TRANSFERS:
        res = [r for r in runs[v].get("results", []) if r["track"] in tracks]
        fin = [r for r in res if r.get("status") == "finished"]
        times = [r["truck"]["race_time"] for r in fin]
        mph = [r["truck"]["avg_mph"] for r in fin]
        out[v] = {
            "finished": len(fin),
            "total": len(res),
            "completion": (len(fin) / len(res) * 100.0) if res else 0.0,
            "mean_mph": statistics.mean(mph) if mph else 0.0,
            "median_mph": statistics.median(mph) if mph else 0.0,
            "mean_time": statistics.mean(times) if times else 0.0,
            "median_time": statistics.median(times) if times else 0.0,
            "field": runs[v].get("all_finished_avg", 0.0) * 100.0,
        }
    return out


def line_svg(stats, metric, title, ylabel, digits=1, lower_better=False):
    W, H = 1200, 330
    padL, padR, padT, padB = 62, 26, 42, 46
    iw, ih = W - padL - padR, H - padT - padB
    vals = [st[metric] for mode, _, _ in MODES for v, st in stats[mode].items() if st["completion"] > 0]
    lo, hi = min(vals), max(vals)
    span = max(hi - lo, 1e-6)
    lo -= span * 0.16
    hi += span * 0.16

    def x_at(v):
        return padL + iw * (TRANSFERS.index(v) / max(1, len(TRANSFERS) - 1))

    def y_at(val):
        return padT + ih * (hi - val) / (hi - lo)

    s = [f'<svg viewBox="0 0 {W} {H}" style="width:100%;height:auto;display:block">']
    for k in range(6):
        val = lo + (hi - lo) * k / 5
        y = y_at(val)
        s.append(f'<line x1="{padL}" x2="{W-padR}" y1="{y:.1f}" y2="{y:.1f}" stroke="#27324f"/>')
        s.append(f'<text x="{padL-9}" y="{y+4:.1f}" text-anchor="end" font-size="11" fill="#8fa0c4">{val:.{digits}f}</text>')
    for v in TRANSFERS:
        x = x_at(v)
        default = v == 1500
        s.append(f'<line x1="{x:.1f}" x2="{x:.1f}" y1="{padT}" y2="{padT+ih}" stroke="{"#6b7a9c" if default else "#1a2540"}" stroke-dasharray="{"4 4" if default else "none"}" stroke-width="{1.3 if default else 1}"/>')
        s.append(f'<text x="{x:.1f}" y="{padT+ih+17}" text-anchor="middle" font-size="10.5" fill="{"#cfdcff" if default else "#8fa0c4"}" font-weight="{"700" if default else "400"}">{v}</text>')
    s.append(f'<text x="{W/2}" y="22" text-anchor="middle" font-size="14" fill="#cfdcff">{escape(title)}</text>')
    s.append(f'<text x="{padL-44}" y="{padT+ih/2}" transform="rotate(-90 {padL-44} {padT+ih/2})" text-anchor="middle" font-size="11" fill="#8fa0c4">{escape(ylabel)}</text>')
    s.append(f'<text x="{padL+iw/2}" y="{H-8}" text-anchor="middle" font-size="11" fill="#8fa0c4">transfer setting (1500 = default, dashed)</text>')
    for mode, label, col in MODES:
        pts = []
        for v in TRANSFERS:
            st = stats[mode][v]
            if st["completion"] <= 0:
                continue
            pts.append((v, x_at(v), y_at(st[metric]), st))
        poly = " ".join(f"{x:.1f},{y:.1f}" for _, x, y, _ in pts)
        s.append(f'<polyline points="{poly}" fill="none" stroke="{col}" stroke-width="2.4" opacity=".95"/>')
        best_v = max(
            [v for v in TRANSFERS if stats[mode][v]["completion"] > 0],
            key=lambda v: (stats[mode][v]["completion"], -stats[mode][v][metric] if lower_better else stats[mode][v][metric]),
        )
        for v, x, y, st in pts:
            r = 4.2 if v == best_v else 3.2
            s.append(
                f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{r}" fill="{col}" stroke="#0b1222" stroke-width="1.2">'
                f'<title>{label} · transfer {v}: {st[metric]:.{digits}f} (mean MPH {st["mean_mph"]:.2f}, mean time {st["mean_time"]:.2f} s, {st["finished"]}/{st["total"]} finished)</title></circle>'
            )
            if v in (1200, 1500, 1800):
                s.append(f'<text x="{x:.1f}" y="{y-9:.1f}" text-anchor="middle" font-size="9.5" fill="{col}">{st[metric]:.{digits}f}</text>')
        # label line at right edge
        last_x, last_y = pts[-1][1], pts[-1][2]
        s.append(f'<text x="{min(last_x+8, W-padR+2):.1f}" y="{last_y+4:.1f}" font-size="11" fill="{col}" font-weight="600">{escape(label.split(" (")[0])}</text>')
    s.append("</svg>")
    return "".join(s)


def heatmap_svg(maps, stats, tracks, mode_label):
    W = 1280
    padL, padR, padT = 132, 142, 62
    row_h = 27
    H = padT + row_h * len(tracks) + 18
    cell_w = (W - padL - padR) / len(TRANSFERS)
    base_v = 1500
    pcts = []
    for t in tracks:
        bt = maps[base_v].get(t)
        if not bt or bt.get("status") != "finished":
            continue
        for v in TRANSFERS:
            r = maps[v].get(t)
            if r and r.get("status") == "finished":
                pcts.append((r["truck"]["race_time"] / bt["truck"]["race_time"] - 1.0) * 100.0)
    limit = max(0.25, max((abs(p) for p in pcts), default=1.0))
    s = [f'<svg viewBox="0 0 {W} {H}" style="width:100%;height:auto;display:block">']
    s.append(f'<text x="{padL}" y="18" font-size="13" fill="#cfdcff" font-weight="600">{escape(mode_label)}: race-time change vs transfer 1500 (%)</text>')
    s.append(f'<text x="{W-padR}" y="18" text-anchor="end" font-size="10.5" fill="#8fa0c4">green faster · red slower · scale ±{limit:.1f}%</text>')
    s.append(f'<text x="{padL + cell_w*len(TRANSFERS)/2:.1f}" y="38" text-anchor="middle" font-size="11" fill="#8fa0c4">transfer setting</text>')
    s.append(f'<text x="{W-padR+8}" y="38" font-size="11" fill="#8fa0c4">best setting (vs 1500)</text>')
    for ci, v in enumerate(TRANSFERS):
        x = padL + (ci + 0.5) * cell_w
        s.append(f'<text x="{x:.1f}" y="{padT-8}" text-anchor="middle" font-size="10.5" fill="{"#e8eefc" if v == 1500 else "#8fa0c4"}" font-weight="{"700" if v == 1500 else "400"}">{v}</text>')
    for ri, t in enumerate(tracks):
        y = padT + ri * row_h
        short = t.split("/")[-1].replace(".SIT", "").replace(".SI2", "")
        base = maps[base_v].get(t)
        base_ok = base and base.get("status") == "finished"
        s.append(f'<text x="{padL-10}" y="{y+17.5}" text-anchor="end" font-size="11" fill="#cfdcff" font-family="ui-monospace,Menlo,monospace">{escape(short)}</text>')
        row_best = None
        for ci, v in enumerate(TRANSFERS):
            x = padL + ci * cell_w
            r = maps[v].get(t)
            if r and r.get("status") == "finished" and base_ok:
                rt = r["truck"]["race_time"]
                pct = (rt / base["truck"]["race_time"] - 1.0) * 100.0
                col = heat_color(pct, limit)
                txt = f"{pct:+.1f}%"
                tip = f"{t} · transfer {v}: {rt:.2f} s, {r['truck']['avg_mph']:.2f} MPH ({pct:+.2f}% time vs 1500)"
                if row_best is None or rt < row_best[0]:
                    row_best = (rt, v, pct)
            elif r:
                col = "#4a1f2a"
                txt = "DNF"
                tip = f"{t} · transfer {v}: DNF ({r.get('failure') or r.get('status')})"
            else:
                col = "#141d31"
                txt = "—"
                tip = f"{t} · transfer {v}: no result"
            stroke = "#e8eefc" if v == 1500 and base_ok and r and r.get("status") == "finished" else "#0b1222"
            sw = 1.6 if stroke == "#e8eefc" else 1.0
            s.append(f'<rect x="{x+1:.1f}" y="{y+1:.1f}" width="{cell_w-2:.1f}" height="{row_h-2:.1f}" rx="3" fill="{col}" stroke="{stroke}" stroke-width="{sw}"><title>{escape(tip)}</title></rect>')
            s.append(f'<text x="{x+cell_w/2:.1f}" y="{y+17.5}" text-anchor="middle" font-size="9.5" fill="#e8eefc" pointer-events="none">{txt}</text>')
        if row_best:
            _, bv, bp = row_best
            bx = W - padR + 8
            s.append(f'<text x="{bx}" y="{y+17.5}" font-size="11" fill="#e8eefc" font-family="ui-monospace,Menlo,monospace">{bv} <tspan fill="{"#38d996" if bp < -0.05 else "#8fa0c4"}">{bp:+.1f}%</tspan></text>')
        else:
            s.append(f'<text x="{W-padR+8}" y="{y+17.5}" font-size="11" fill="#ff5d73">—</text>')
    s.append("</svg>")
    return "".join(s)


def main():
    dirpath = sys.argv[1]
    outpath = sys.argv[2]
    data = load_runs(dirpath)
    all_maps = {mode: {v: track_map(data[mode][v]) for v in TRANSFERS} for mode, _, _ in MODES}
    all_tracks = sorted(set().union(*(set(all_maps[m][1500].keys()) for m, _, _ in MODES)))
    tracks = [t for t in all_tracks if not is_summit(t)]
    summit_tracks = [t for t in all_tracks if is_summit(t)]
    maps = {mode: {v: {t: all_maps[mode][v][t] for t in tracks if t in all_maps[mode][v]} for v in TRANSFERS} for mode, _, _ in MODES}
    stats = {mode: stats_for(data[mode], tracks) for mode, _, _ in MODES}

    def best_transfer(mode):
        return max(TRANSFERS, key=lambda v: (stats[mode][v]["completion"], stats[mode][v]["mean_mph"]))

    best = {mode: best_transfer(mode) for mode, _, _ in MODES}

    # per-track winners and sensitivity
    track_winners = {}
    win_counts = {mode: Counter() for mode, _, _ in MODES}
    for t in tracks:
        track_winners[t] = {}
        for mode, _, _ in MODES:
            fin = [(v, maps[mode][v][t]["truck"]["race_time"], maps[mode][v][t]["truck"]["avg_mph"]) for v in TRANSFERS if t in maps[mode][v] and maps[mode][v][t].get("status") == "finished"]
            if not fin:
                track_winners[t][mode] = None
                continue
            bv, bt, bm = min(fin, key=lambda x: x[1])
            base = maps[mode][1500].get(t)
            base_ok = base and base.get("status") == "finished"
            pct = ((bt / base["truck"]["race_time"] - 1.0) * 100.0) if base_ok else None
            spread = max(x[1] for x in fin) - min(x[1] for x in fin)
            track_winners[t][mode] = {"v": bv, "time": bt, "mph": bm, "pct": pct, "spread": spread}
            win_counts[mode][bv] += 1

    # KPI cards
    cards = []
    for mode, label, col in MODES:
        bv = best[mode]
        st = stats[mode][bv]
        base = stats[mode][1500]
        if bv == 1500:
            cmp_txt = "Already the 1500 default — best mean speed in the sweep"
        else:
            cmp_txt = f"vs 1500: {st['mean_mph']-base['mean_mph']:+.2f} MPH · {st['mean_time']-base['mean_time']:+.2f} s"
        cards.append(
            f'<div class="kpi"><div class="lab">Best mean speed · {escape(label)} · transfer {bv}</div>'
            f'<div class="val" style="color:{col}">{st["mean_mph"]:.1f} <span class="unit">MPH</span></div>'
            f'<div class="sub">{st["finished"]}/{st["total"]} finished · mean {st["mean_time"]:.2f} s · median {st["median_mph"]:.2f} MPH<br>{cmp_txt}</div></div>'
        )
    base_s, base_m = stats["single"][1500], stats["multi"][1500]
    cards.append(
        f'<div class="kpi"><div class="lab">Default transfer 1500</div>'
        f'<div class="val" style="color:#c7d4f2">{base_s["mean_mph"]:.1f} <span class="unit">MPH single</span></div>'
        f'<div class="sub">Single mean {base_s["mean_time"]:.2f} s · {base_s["finished"]}/{base_s["total"]} finished<br>Multi mean {base_m["mean_mph"]:.1f} MPH · {base_m["mean_time"]:.2f} s · {base_m["finished"]}/{base_m["total"]} finished</div></div>'
    )

    def top_winners(mode):
        if not win_counts[mode]:
            return [], 0
        mx = max(win_counts[mode].values())
        return sorted(v for v, c in win_counts[mode].items() if c == mx), mx

    tw_s, tw_sn = top_winners("single")
    tw_m, tw_mn = top_winners("multi")
    tw_s_txt = " & ".join(map(str, tw_s)) if tw_s else "—"
    tw_m_txt = " & ".join(map(str, tw_m)) if tw_m else "—"
    tw_label = "Most frequent track winners (tied)" if len(tw_s) > 1 else "Most frequent track winner"
    single_verb = "win" if len(tw_s) > 1 else "wins"
    multi_verb = "win" if len(tw_m) > 1 else "wins"
    cards.append(
        f'<div class="kpi"><div class="lab">{tw_label}</div>'
        f'<div class="val" style="color:#ffc857">{tw_s_txt} <span class="unit">single</span></div>'
        f'<div class="sub">Single: {tw_s_txt} {single_verb} {tw_sn}/{len(tracks)} tracks{" each" if len(tw_s) > 1 else ""}<br>Multi: {tw_m_txt} {multi_verb} {tw_mn}/{len(tracks)}</div></div>'
    )

    # effect table vs 1500
    effect_rows = []
    for v in TRANSFERS:
        default_tag = " <span class='mini'>default</span>" if v == 1500 else ""
        cells = [f"<td class='mono'>{v}{default_tag}</td>"]
        for mode, _, _ in MODES:
            st, base = stats[mode][v], stats[mode][1500]
            cells.append(
                f"<td class='num'>{st['completion']:.0f}%</td>"
                f"<td class='num'>{st['mean_mph']:.2f}</td>"
                f"<td class='num'>{st['mean_time']:.2f}</td>"
                f"<td class='num'>{st['mean_mph']-base['mean_mph']:+.2f}</td>"
                f"<td class='num'>{st['mean_time']-base['mean_time']:+.2f}</td>"
            )
        effect_rows.append("<tr>" + "".join(cells) + "</tr>")

    # track winner table rows
    winner_rows = []
    for t in tracks:
        cells = [f"<td class='track'>{escape(t)}</td>"]
        for mode, _, _ in MODES:
            w = track_winners[t][mode]
            if w:
                cells.append(
                    f"<td class='num'>{w['v']}</td>"
                    f"<td class='num'>{w['pct']:+.2f}%</td>" if w["pct"] is not None else f"<td class='num'>{w['v']}</td><td class='num'>—</td>"
                )
                cells.append(f"<td class='num'>{w['spread']:.2f} s</td>")
            else:
                cells.append("<td class='num bad' colspan='3'>no finishers</td>")
        winner_rows.append("<tr>" + "".join(cells) + "</tr>")

    # insights
    def pct_change(mode, v):
        return (stats[mode][v]["mean_time"] / stats[mode][1500]["mean_time"] - 1.0) * 100.0

    worst = {mode: max(TRANSFERS, key=lambda v: stats[mode][v]["mean_time"]) for mode, _, _ in MODES}
    insights = []
    for mode, label, _ in MODES:
        bv_speed = best[mode]
        bv_time = max(TRANSFERS, key=lambda v: (stats[mode][v]["completion"], -stats[mode][v]["mean_time"]))
        delta_speed = stats[mode][bv_speed]["mean_mph"] - stats[mode][1500]["mean_mph"]
        delta_time = stats[mode][bv_time]["mean_time"] - stats[mode][1500]["mean_time"]
        if bv_speed == bv_time:
            insights.append(
                f"{label}: transfer <b>{bv_speed}</b> is best on both mean speed ({stats[mode][bv_speed]['mean_mph']:.2f} MPH, "
                f"{delta_speed:+.2f} MPH vs 1500) and mean time ({stats[mode][bv_speed]['mean_time']:.2f} s, "
                f"{delta_time:+.2f} s vs 1500). Slowest transfer is <b>{worst[mode]}</b> ({pct_change(mode, worst[mode]):+.2f}% time vs 1500)."
            )
        else:
            insights.append(
                f"{label}: fastest mean speed is transfer <b>{bv_speed}</b> ({stats[mode][bv_speed]['mean_mph']:.2f} MPH, "
                f"{delta_speed:+.2f} MPH, {stats[mode][bv_speed]['mean_time']:.2f} s, {pct_change(mode, bv_speed):+.2f}% time vs 1500); "
                f"fastest mean time is transfer <b>{bv_time}</b> ({stats[mode][bv_time]['mean_time']:.2f} s, {delta_time:+.2f} s vs 1500, "
                f"{stats[mode][bv_time]['mean_mph']:.2f} MPH). Slowest transfer is <b>{worst[mode]}</b> ({pct_change(mode, worst[mode]):+.2f}% time vs 1500)."
            )
    insights.append(
        f"Per track the optimum moves: {len(tracks)-win_counts['single'].get(1500,0)}/{len(tracks)} single-lap tracks and "
        f"{len(tracks)-win_counts['multi'].get(1500,0)}/{len(tracks)} multi races are fastest away from the 1500 default; "
        f"{len([v for v in TRANSFERS if win_counts['single'][v] or win_counts['multi'][v]])} of the 15 transfer settings win at least one track in either mode. "
        f"The overall spread is small ({max(stats['single'][v]['mean_mph'] for v in TRANSFERS)-min(stats['single'][v]['mean_mph'] for v in TRANSFERS):.2f} MPH single, "
        f"{max(stats['multi'][v]['mean_mph'] for v in TRANSFERS)-min(stats['multi'][v]['mean_mph'] for v in TRANSFERS):.2f} MPH multi), so most settings are close."
    )

    kpi_cards = "".join(cards)
    stat_rows_html = "".join(effect_rows)
    winner_html = "".join(winner_rows)
    insight_html = "".join(f"<li>{x}</li>" for x in insights)

    html = f'''<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Stock MTM2 tracks · transfer setting comparison</title>
<style>
:root{{--bg:#080c18;--panel:#111a2e;--panel2:#18233c;--ink:#e8eefc;--muted:#8fa0c4;--red:#ff5d73;--green:#38d996;--amber:#ffc857;--blue:#5aa9ff;--line:#223052}}
*{{box-sizing:border-box}}body{{margin:0;background:radial-gradient(circle at 15% 0%,#13203c,#080c18 55%);color:var(--ink);font-family:"Avenir Next","Segoe UI",system-ui,sans-serif}}
header{{padding:24px 28px 8px}}h1{{margin:0;font-size:25px;letter-spacing:.01em}}.sub{{color:var(--muted);font-size:13px}}
.wrap{{padding:8px 24px 40px;display:grid;gap:16px}}
.kpis{{display:grid;grid-template-columns:repeat(auto-fit,minmax(260px,1fr));gap:12px}}
.kpi{{background:var(--panel);border:1px solid var(--line);border-radius:14px;padding:12px 14px}}
.kpi .lab{{font-size:11px;text-transform:uppercase;letter-spacing:.09em;color:var(--muted)}}.kpi .val{{font-size:30px;font-weight:700;margin-top:3px}} .kpi .unit{{font-size:12px;font-weight:500;color:var(--muted)}} .kpi .sub{{font-size:11.5px;margin-top:3px;color:var(--muted);line-height:1.45}}
.panel{{background:var(--panel);border:1px solid var(--line);border-radius:16px;padding:14px 16px;min-width:0}}
.panel h2{{margin:0 0 8px;font-size:16px;color:#cfdcff}}.panel .desc{{color:var(--muted);font-size:12px;margin-bottom:10px;line-height:1.45}}
table{{width:100%;border-collapse:collapse;font-size:12.5px}}th{{text-align:left;color:var(--muted);padding:6px 8px;border-bottom:1px solid var(--line);position:sticky;top:0;background:var(--panel);cursor:pointer;font-weight:600}}
td{{padding:5px 8px;border-bottom:1px solid #1a2540}}td.num,th.num{{text-align:right;font-variant-numeric:tabular-nums}}td.track,td.mono{{font-family:ui-monospace,Menlo,monospace;font-size:11.5px}}td.bad{{color:var(--red)}}
.mini{{color:var(--muted);font-size:10.5px}} .tablewrap{{max-height:620px;overflow:auto;border-radius:10px}}
.grid2{{display:grid;grid-template-columns:1fr 1fr;gap:16px}}@media(max-width:1000px){{.grid2{{grid-template-columns:1fr}}}}
.legend{{display:flex;gap:16px;flex-wrap:wrap;font-size:12px;color:var(--muted);margin:4px 0 8px}}
.sw{{display:inline-block;width:12px;height:12px;border-radius:3px;margin-right:5px;vertical-align:middle}}
ul.insights{{margin:4px 0 0 18px;padding:0;color:#cfdcff;font-size:12.5px;line-height:1.7}}ul.insights b{{color:#fff}}
.heatlegend{{display:flex;align-items:center;gap:10px;font-size:11.5px;color:var(--muted);margin:2px 0 12px;flex-wrap:wrap}}
.heatbar{{width:220px;height:10px;border-radius:5px;background:linear-gradient(90deg,rgb(43,182,115),rgb(27,41,66),rgb(229,72,77));border:1px solid var(--line)}}
</style></head><body>
<header><h1>Stock MTM2 tracks · transfer setting sweep (600–2000)</h1>
<div class="sub">All 15 transfer settings (step 100) tuned on the 13 retail stock track PODs · tire cut Medium (1), suspension Medium (1), difficulty Professional · the 12 circuit/rally levels are scored below (SUMMIT1–3 are Summit Rumble arenas without lap times) · single 60 trials/setting, multi 50 trials/setting, warm-started from the 1500 Medium profiles · single 1 lap, multi 8 trucks</div></header>
<div class="wrap">
<div class="kpis">{kpi_cards}</div>

<div class="panel"><h2>What the sweep shows</h2><ul class="insights">{insight_html}</ul></div>

<div class="panel"><h2>Mean speed by transfer setting</h2>
<div class="desc">Average race speed of the finishing stock circuit/rally levels. Hover any point for mean time, completion and median details.</div>
<div class="legend"><span><i class="sw" style="background:#5aa9ff"></i>Single truck</span><span><i class="sw" style="background:#38d996"></i>8-truck race (truck 0)</span></div>
{line_svg(stats, "mean_mph", "Mean average MPH across stock tracks", "mean average MPH", 1, False)}
{line_svg(stats, "mean_time", "Mean race time across stock tracks", "mean race time (s)", 1, True)}
</div>

<div class="panel"><h2>Transfer heatmaps: race-time change vs 1500</h2>
<div class="desc">Each cell is that track's tuned race time at the column's transfer setting versus the same track at transfer 1500 (green = faster, red = slower). The 1500 column is outlined in white; the right column names each track's fastest setting and its change vs 1500. Hover a cell for MPH and exact seconds.</div>
<div class="heatlegend"><span>faster than 1500</span><div class="heatbar"></div><span>slower than 1500</span><span>· each heatmap uses its own saturated scale shown in its title</span></div>
{heatmap_svg(maps["single"], stats["single"], tracks, "Single truck")}
{heatmap_svg(maps["multi"], stats["multi"], tracks, "8-truck race (truck 0)")}
</div>

<div class="panel"><h2>Every transfer setting</h2>
<div class="desc">Click a column heading to sort. Completion, mean speed and mean race time over the 12 stock circuit/rally levels, with deltas versus the 1500 default.</div>
<div class="tablewrap"><table id="transfertable"><thead><tr>
<th rowspan="2">Transfer</th>
<th colspan="5" style="text-align:center">Single truck</th>
<th colspan="5" style="text-align:center">8-truck race (truck 0)</th>
</tr><tr>
<th class="num">Done</th><th class="num">Mean MPH</th><th class="num">Mean s</th><th class="num">Δ MPH</th><th class="num">Δ s</th>
<th class="num">Done</th><th class="num">Mean MPH</th><th class="num">Mean s</th><th class="num">Δ MPH</th><th class="num">Δ s</th>
</tr></thead><tbody>{stat_rows_html}</tbody></table></div></div>

<div class="panel"><h2>Per-track fastest transfer setting</h2>
<div class="desc">The best of the 15 tuned settings on each stock circuit/rally level, how much faster it is than 1500, and the spread from fastest to slowest setting on that track.</div>
<div class="tablewrap"><table id="winnertable"><thead><tr>
<th rowspan="2">Track</th>
<th colspan="3" style="text-align:center">Single truck</th>
<th colspan="3" style="text-align:center">8-truck race (truck 0)</th>
</tr><tr>
<th class="num">Best transfer</th><th class="num">vs 1500</th><th class="num">Spread</th>
<th class="num">Best transfer</th><th class="num">vs 1500</th><th class="num">Spread</th>
</tr></thead><tbody>{winner_html}</tbody></table></div></div>

<div class="panel"><h2>Notes</h2>
<div class="desc" style="margin:0">All 15 SIT levels in the 13 retail track PODs were tuned, including the three SUMMIT arena levels; only the 12 timed circuit/rally levels enter the averages and heatmaps. Each transfer setting started from the stock Medium-tire / Medium-suspension / 1500-transfer profile and ran a shorter tuning pass (60 trials single, 50 trials multi) to map the gear curve, so treat small gaps between adjacent settings as within search noise. Raw results: <code>ai-lab-out/stock_transfer_{{single,multi}}_{{600..2000}}.json</code>; per-setting profiles: <code>ai-lab-out/stock_profiles_transfer_{{single,multi}}_{{600..2000}}.json</code>.</div></div>
</div>
<script>
document.querySelectorAll('#transfertable th, #winnertable th').forEach((th) => {{
  th.addEventListener('click', () => {{
    const table = th.closest('table');
    const tb = table.querySelector('tbody');
    const rows = [...tb.rows];
    const headerRow = th.parentElement.rowIndex;
    if (headerRow === 0 && th.colSpan > 1) return;
    if (headerRow === 1) return;
    const asc = th.dataset.asc !== '1'; th.dataset.asc = asc ? '1' : '0';
    const idx = [...th.parentElement.children].indexOf(th);
    rows.sort((a, b) => {{
      const x = a.cells[idx]?.textContent || '', y = b.cells[idx]?.textContent || '';
      const nx = parseFloat(x), ny = parseFloat(y);
      const c = (!isNaN(nx) && !isNaN(ny)) ? nx - ny : x.localeCompare(y);
      return asc ? c : -c;
    }});
    rows.forEach(r => tb.appendChild(r));
  }});
}});
</script></body></html>'''
    open(outpath, "w").write(html)
    print(f"wrote {outpath} ({len(html)} bytes)")


if __name__ == "__main__":
    main()
