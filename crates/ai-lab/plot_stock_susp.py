#!/usr/bin/env python3
"""Build the stock-track suspension-setting comparison report from ai-lab result JSONs.

Usage: python3 crates/ai-lab/plot_stock_susp.py ai-lab-out ai-lab-out/stock_suspension_report.html
Expects stock_susp_{single,multi}_{soft,medium,hard}.json in the output directory.
"""
import json
import os
import statistics
import sys
from html import escape

DEPTHS = [("soft", "suspension 0 (soft)", "#ffc857"), ("medium", "suspension 1 (medium)", "#5aa9ff"), ("hard", "suspension 2 (hard)", "#38d996")]


def load_runs(dirpath):
    data = {}
    for mode in ("single", "multi"):
        data[mode] = {}
        for depth, _, _ in DEPTHS:
            path = os.path.join(dirpath, f"stock_susp_{mode}_{depth}.json")
            data[mode][depth] = json.load(open(path)) if os.path.exists(path) else {"results": []}
    return data


def track_map(run):
    return {r["track"]: r for r in run.get("results", [])}


def fmt(x, d=1):
    return "—" if x is None else f"{x:.{d}f}"


def grouped_speed_svg(tracks, by_depth, height=360, title=""):
    W = 1200
    H = height
    padL, padR, padT, padB = 52, 16, 30, 132
    all_vals = []
    for t in tracks:
        for depth, _, _ in DEPTHS:
            r = by_depth[depth].get(t)
            if r and r.get("status") == "finished":
                all_vals.append(r["truck"]["avg_mph"])
    max_v = max(all_vals + [10]) * 1.12
    n = max(1, len(tracks))
    iw = W - padL - padR
    ih = H - padT - padB
    group_w = iw / n
    bar_w = group_w * 0.24
    s = [f'<svg viewBox="0 0 {W} {H}" style="width:100%;height:auto;display:block">']
    for k in range(5):
        y = padT + ih - ih * k / 4
        s.append(f'<line x1="{padL}" x2="{W-padR}" y1="{y:.1f}" y2="{y:.1f}" stroke="#27324f"/>')
        s.append(f'<text x="{padL-8}" y="{y+4:.1f}" text-anchor="end" font-size="11" fill="#8fa0c4">{max_v*k/4:.0f}</text>')
    for i, t in enumerate(tracks):
        gx = padL + i * group_w
        for j, (depth, label, col) in enumerate(DEPTHS):
            r = by_depth[depth].get(t)
            if not r:
                continue
            x = gx + group_w * 0.50 + (j - 1) * bar_w - bar_w * 0.04
            if r.get("status") == "finished":
                v = r["truck"]["avg_mph"]
                h = max(1, ih * v / max_v)
                y = padT + ih - h
                s.append(f'<rect x="{x:.1f}" y="{y:.1f}" width="{bar_w*0.92:.1f}" height="{h:.1f}" rx="2" fill="{col}" opacity=".9"><title>{escape(t)} · {label}: {v:.2f} MPH · {r["truck"]["race_time"]:.1f} s</title></rect>')
            else:
                s.append(f'<rect x="{x:.1f}" y="{padT+ih-4:.1f}" width="{bar_w*0.92:.1f}" height="4" fill="#ff5d73"><title>{escape(t)} · {label}: DNF</title></rect>')
        short = t.split("/")[-1].replace(".SIT", "").replace(".SI2", "")
        s.append(f'<text transform="translate({gx+group_w*0.5:.1f},{padT+ih+10}) rotate(-55)" font-size="10" fill="#b8c6e6">{escape(short)}</text>')
    s.append(f'<text x="13" y="{padT+ih/2}" transform="rotate(-90 13 {padT+ih/2})" text-anchor="middle" font-size="11" fill="#8fa0c4">average MPH</text>')
    s.append(f'<text x="{W/2}" y="18" text-anchor="middle" font-size="13" fill="#cfdcff">{escape(title)}</text>')
    s.append("</svg>")
    return "".join(s)


def delta_svg(tracks, by_depth, height=300, title=""):
    """Per-track time delta vs medium (seconds): soft/medium/hard bars. Positive = slower than medium."""
    W, H = 1200, height
    padL, padR, padT, padB = 52, 16, 30, 132
    iw, ih = W - padL - padR, H - padT - padB
    deltas = {}
    max_abs = 1.0
    for t in tracks:
        rm = by_depth["medium"].get(t)
        for depth, _, _ in DEPTHS:
            r = by_depth[depth].get(t)
            if rm and r and rm.get("status") == "finished" and r.get("status") == "finished":
                d = r["truck"]["race_time"] - rm["truck"]["race_time"]
                if depth == "medium":
                    d = 0.0
                deltas[(t, depth)] = d
                max_abs = max(max_abs, abs(d))
    max_abs *= 1.15
    n = max(1, len(tracks))
    group_w = iw / n
    bar_w = group_w * 0.24
    zero_y = padT + ih / 2
    s = [f'<svg viewBox="0 0 {W} {H}" style="width:100%;height:auto;display:block">']
    for k in range(-2, 3):
        y = zero_y - (ih / 2) * (k / 2) * 0.95
        s.append(f'<line x1="{padL}" x2="{W-padR}" y1="{y:.1f}" y2="{y:.1f}" stroke="#27324f"/>')
        s.append(f'<text x="{padL-8}" y="{y+4:.1f}" text-anchor="end" font-size="11" fill="#8fa0c4">{max_abs*k/2:+.0f}s</text>')
    for i, t in enumerate(tracks):
        gx = padL + i * group_w
        for j, (depth, label, col) in enumerate(DEPTHS):
            if (t, depth) not in deltas:
                continue
            d = deltas[(t, depth)]
            x = gx + group_w * 0.50 + (j - 1) * bar_w - bar_w * 0.04
            h = (abs(d) / max_abs) * (ih / 2) * 0.95
            y = zero_y - h if d >= 0 else zero_y
            fill = "#6c7894" if depth == "medium" else col
            s.append(f'<rect x="{x:.1f}" y="{y:.1f}" width="{bar_w*0.92:.1f}" height="{max(1,h):.1f}" rx="2" fill="{fill}" opacity=".9"><title>{escape(t)} · {label}: {d:+.2f} s vs medium</title></rect>')
        short = t.split("/")[-1].replace(".SIT", "").replace(".SI2", "")
        s.append(f'<text transform="translate({gx+group_w*0.5:.1f},{padT+ih+10}) rotate(-55)" font-size="10" fill="#b8c6e6">{escape(short)}</text>')
    s.append(f'<text x="13" y="{padT+ih/2}" transform="rotate(-90 13 {padT+ih/2})" text-anchor="middle" font-size="11" fill="#8fa0c4">time vs medium (s; + slower)</text>')
    s.append(f'<text x="{W/2}" y="18" text-anchor="middle" font-size="13" fill="#cfdcff">{escape(title)}</text>')
    s.append("</svg>")
    return "".join(s)


def hist_svg(vals_by_depth, title="", height=150):
    W, H = 520, height
    padL, padR, padT, padB = 36, 12, 24, 26
    all_v = [v for vs in vals_by_depth.values() for v in vs]
    if not all_v:
        return ""
    lo = 0.0
    hi = max(20.0, max(all_v) * 1.05)
    bins = 12
    iw, ih = W - padL - padR, H - padT - padB
    bw = iw / bins
    s = [f'<svg viewBox="0 0 {W} {H}" style="width:100%;height:auto;display:block">']
    for depth, label, col in DEPTHS:
        vals = vals_by_depth.get(depth, [])
        counts = [0] * bins
        for v in vals:
            b = min(bins - 1, max(0, int((v - lo) / (hi - lo) * bins)))
            counts[b] += 1
        mx = max(counts) or 1
        s.append(f'<path d="" fill="none"/>')
        for i, c in enumerate(counts):
            if not c:
                continue
            h = ih * c / mx * 0.95
            x = padL + i * bw
            s.append(f'<rect x="{x+1:.1f}" y="{padT+ih-h:.1f}" width="{max(1,bw-2):.1f}" height="{h:.1f}" fill="{col}" opacity="0.25"><title>{label}: {lo+(hi-lo)*i/bins:.0f}-{lo+(hi-lo)*(i+1)/bins:.0f} MPH: {c}</title></rect>')
        # overlay line of counts (normalized to that depth's max count)
        pts = []
        for i, c in enumerate(counts):
            x = padL + (i + 0.5) * bw
            y = padT + ih - ih * c / mx * 0.95
            pts.append(f"{x:.1f},{y:.1f}")
        s.append(f'<polyline points="{" ".join(pts)}" fill="none" stroke="{col}" stroke-width="2"/>')
    for k in range(4):
        v = lo + (hi - lo) * k / 3
        x = padL + iw * k / 3
        s.append(f'<text x="{x:.1f}" y="{H-7}" text-anchor="middle" font-size="9" fill="#8fa0c4">{v:.0f}</text>')
    s.append(f'<text x="{W/2}" y="14" text-anchor="middle" font-size="12" fill="#cfdcff">{escape(title)}</text>')
    s.append("</svg>")
    return "".join(s)


def main():
    dirpath = sys.argv[1]
    outpath = sys.argv[2]
    data = load_runs(dirpath)
    maps = {mode: {depth: track_map(data[mode][depth]) for depth, _, _ in DEPTHS} for mode in ("single", "multi")}
    all_tracks = sorted(set().union(*(set(maps[mode][depth].keys()) for mode in maps for depth, _, _ in DEPTHS)))
    def is_summit(t):
        return t.split("/")[-1].upper().startswith("SUMMIT")
    tracks = [t for t in all_tracks if not is_summit(t)]
    summit_tracks = [t for t in all_tracks if is_summit(t)]
    # stats over the timed circuit/rally stock levels (Summit Rumble arenas have no lap times)
    stats = {}
    for mode in ("single", "multi"):
        stats[mode] = {}
        for depth, _, _ in DEPTHS:
            run = data[mode][depth]
            res = [r for r in run.get("results", []) if r["track"] in tracks]
            fin = [r for r in res if r.get("status") == "finished"]
            times = [r["truck"]["race_time"] for r in fin]
            mph = [r["truck"]["avg_mph"] for r in fin]
            stats[mode][depth] = {
                "finished": len(fin),
                "total": len(res),
                "completion": (len(fin) / len(res) * 100.0) if res else 0.0,
                "mean_mph": statistics.mean(mph) if mph else 0.0,
                "median_mph": statistics.median(mph) if mph else 0.0,
                "mean_time": statistics.mean(times) if times else 0.0,
                "median_time": statistics.median(times) if times else 0.0,
                "field": run.get("all_finished_avg", 0.0) * 100.0,
            }

    kpi_cards = []
    for mode, mode_label in [("single", "Single truck"), ("multi", "8-truck race")]:
        for depth, label, col in DEPTHS:
            st = stats[mode][depth]
            kpi_cards.append(
                f'<div class="kpi"><div class="lab">{mode_label} · {label}</div>'
                f'<div class="val" style="color:{col}">{st["completion"]:.0f}%</div>'
                f'<div class="sub">{st["finished"]}/{st["total"]} finished · mean {st["mean_mph"]:.1f} MPH · median {st["median_mph"]:.1f} MPH</div></div>'
            )

    # effect summary
    effect_rows = []
    for mode, mode_label in [("single", "Single"), ("multi", "Multi (8 trucks)")]:
        base = stats[mode]["medium"]
        for depth, label, _ in [("soft", "Soft", None), ("hard", "Hard", None)]:
            st = stats[mode][depth]
            effect_rows.append(
                f"<tr><td>{mode_label}</td><td>{label} vs Medium</td>"
                f"<td class='num'>{st['mean_time']-base['mean_time']:+.2f} s</td>"
                f"<td class='num'>{(st['mean_time']/base['mean_time']-1)*100:+.1f}%</td>"
                f"<td class='num'>{st['mean_mph']-base['mean_mph']:+.2f} MPH</td>"
                f"<td class='num'>{st['mean_mph']-base['mean_mph']:+.1f}%</td></tr>"
            )

    table_rows = []
    for t in tracks:
        cells = [f"<td class='track'>{escape(t)}</td>"]
        for mode in ("single", "multi"):
            for depth, _, _ in DEPTHS:
                r = maps[mode][depth].get(t)
                if r and r.get("status") == "finished":
                    cells.append(f"<td class='num'>{r['truck']['race_time']:.2f} s<br><span class='mini'>{r['truck']['avg_mph']:.1f} MPH</span></td>")
                elif r:
                    cells.append("<td class='num bad'>DNF</td>")
                else:
                    cells.append("<td class='num'>—</td>")
            # delta hard vs medium
            rm = maps[mode]["medium"].get(t)
            rd = maps[mode]["hard"].get(t)
            if rm and rd and rm.get("status") == "finished" and rd.get("status") == "finished":
                d = rd["truck"]["race_time"] - rm["truck"]["race_time"]
                cells.append(f"<td class='num'>{d:+.2f} s</td>")
            else:
                cells.append("<td class='num'>—</td>")
        table_rows.append("<tr>" + "".join(cells) + "</tr>")
    for t in summit_tracks:
        cells = [f"<td class='track'>{escape(t)} <span class='mini'>Summit Rumble arena (no lap time)</span></td>"]
        for mode in ("single", "multi"):
            for depth, _, _ in DEPTHS:
                r = maps[mode][depth].get(t)
                if r and r.get("status") == "finished":
                    cells.append(f"<td class='num'>{r['truck']['race_time']:.2f} s<br><span class='mini'>{r['truck']['avg_mph']:.1f} MPH</span></td>")
                elif r:
                    cells.append("<td class='num bad'>DNF</td>")
                else:
                    cells.append("<td class='num'>—</td>")
            cells.append("<td class='num'>—</td>")
        table_rows.append("<tr style='opacity:.65'>" + "".join(cells) + "</tr>")

    html = f'''<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Stock MTM2 tracks · suspension setting comparison</title>
<style>
:root{{--bg:#080c18;--panel:#111a2e;--panel2:#18233c;--ink:#e8eefc;--muted:#8fa0c4;--red:#ff5d73;--green:#38d996;--amber:#ffc857;--blue:#5aa9ff;--line:#223052}}
*{{box-sizing:border-box}}body{{margin:0;background:radial-gradient(circle at 15% 0%,#13203c,#080c18 55%);color:var(--ink);font-family:"Avenir Next","Segoe UI",system-ui,sans-serif}}
header{{padding:24px 28px 8px}}h1{{margin:0;font-size:25px;letter-spacing:.01em}}.sub{{color:var(--muted);font-size:13px}}
.wrap{{padding:8px 24px 40px;display:grid;gap:16px}}
.kpis{{display:grid;grid-template-columns:repeat(auto-fit,minmax(260px,1fr));gap:12px}}
.kpi{{background:var(--panel);border:1px solid var(--line);border-radius:14px;padding:12px 14px}}
.kpi .lab{{font-size:11px;text-transform:uppercase;letter-spacing:.09em;color:var(--muted)}}.kpi .val{{font-size:30px;font-weight:700;margin-top:3px}} .kpi .sub{{font-size:11.5px;margin-top:3px}}
.panel{{background:var(--panel);border:1px solid var(--line);border-radius:16px;padding:14px 16px;min-width:0}}
.panel h2{{margin:0 0 8px;font-size:16px;color:#cfdcff}}.panel .desc{{color:var(--muted);font-size:12px;margin-bottom:10px}}
table{{width:100%;border-collapse:collapse;font-size:12.5px}}th{{text-align:left;color:var(--muted);padding:6px 8px;border-bottom:1px solid var(--line);position:sticky;top:0;background:var(--panel);cursor:pointer;font-weight:600}}
td{{padding:5px 8px;border-bottom:1px solid #1a2540}}td.num,th.num{{text-align:right;font-variant-numeric:tabular-nums}}td.track{{font-family:ui-monospace,Menlo,monospace;font-size:11.5px}}td.bad{{color:var(--red)}}
.mini{{color:var(--muted);font-size:10.5px}} .tablewrap{{max-height:620px;overflow:auto;border-radius:10px}}
.grid2{{display:grid;grid-template-columns:1fr 1fr;gap:16px}}@media(max-width:1000px){{.grid2{{grid-template-columns:1fr}}}}
.legend{{display:flex;gap:16px;flex-wrap:wrap;font-size:12px;color:var(--muted);margin:4px 0 8px}}
.sw{{display:inline-block;width:12px;height:12px;border-radius:3px;margin-right:5px;vertical-align:middle}}
</style></head><body>
<header><h1>Stock MTM2 tracks · suspension setting comparison</h1>
<div class="sub">All 15 SIT levels in the 13 retail track PODs; the 12 circuit/rally levels are scored below (SUMMIT1–3 are Summit Rumble arenas with no lap time, listed at the end of the table) · tuned separately for Soft (0) / Medium (1) / Hard (2) suspension · tire cut Medium (1), transfer 1500, difficulty Professional · single 150 trials/track, multi 100 trials/track</div></header>
<div class="wrap">
<div class="kpis">{''.join(kpi_cards)}</div>

<div class="panel"><h2>Average suspension-setting effect vs Medium</h2>
<div class="desc">Mean race time and mean average speed across the stock levels that finished in that run; positive time = slower than Medium, negative MPH = slower than Medium.</div>
<table><thead><tr><th>Mode</th><th>Comparison</th><th class="num">Mean time Δ</th><th class="num">Time Δ %</th><th class="num">Mean speed Δ</th><th class="num">Speed Δ %</th></tr></thead><tbody>{''.join(effect_rows)}</tbody></table></div>

<div class="panel"><h2>Speed by stock track and suspension setting</h2>
<div class="legend"><span><i class="sw" style="background:#ffc857"></i>Soft (0)</span><span><i class="sw" style="background:#5aa9ff"></i>Medium (1)</span><span><i class="sw" style="background:#38d996"></i>Hard (2)</span></div>
{grouped_speed_svg(tracks, maps['single'], 360, 'Single-truck tuned: average MPH')}
{grouped_speed_svg(tracks, maps['multi'], 360, '8-truck race tuned: truck 0 average MPH')}
</div>

<div class="panel"><h2>Time change vs Medium per stock track (seconds, + slower)</h2>
<div class="desc">Each track's race time minus its Medium race time, using the tuned profile for that depth.</div>
<div class="legend"><span><i class="sw" style="background:#ffc857"></i>Soft − Medium</span><span><i class="sw" style="background:#38d996"></i>Hard − Medium</span></div>
{delta_svg(tracks, maps['single'], 300, 'Single-truck tuned: Δ seconds vs Medium')}
{delta_svg(tracks, maps['multi'], 300, '8-truck race tuned: Δ seconds vs Medium')}
</div>

<div class="grid2">
<div class="panel"><h2>Speed distribution (single)</h2>{hist_svg({d: [r['truck']['avg_mph'] for r in maps['single'][d].values() if r.get('status')=='finished'] for d,_,_ in DEPTHS}, 'Single: average MPH distribution')}</div>
<div class="panel"><h2>Speed distribution (multi)</h2>{hist_svg({d: [r['truck']['avg_mph'] for r in maps['multi'][d].values() if r.get('status')=='finished'] for d,_,_ in DEPTHS}, 'Multi: truck 0 average MPH distribution')}</div>
</div>

<div class="panel"><h2>Every stock track</h2>
<div class="desc">Click a column heading to sort. Race time and average MPH for each mode and suspension setting; the last column of each mode is Hard − Medium time.</div>
<div class="tablewrap"><table id="stocktable"><thead><tr>
<th rowspan="2">Track</th>
<th colspan="3" style="text-align:center">Single truck</th>
<th colspan="2">Single Δ</th>
<th colspan="3" style="text-align:center">8-truck race (truck 0)</th>
<th colspan="2">Multi Δ</th>
</tr><tr>
<th class="num">Soft</th><th class="num">Medium</th><th class="num">Hard</th><th class="num">Hard−Med</th><th class="num">Hard−Med</th>
<th class="num">Soft</th><th class="num">Medium</th><th class="num">Hard</th><th class="num">Hard−Med</th><th class="num">Hard−Med</th>
</tr></thead><tbody>{''.join(table_rows)}</tbody></table></div></div>
</div>
<script>
document.querySelectorAll('#stocktable th').forEach((th, idx) => {{
  th.addEventListener('click', () => {{
    const tb = document.querySelector('#stocktable tbody');
    const rows = [...tb.rows];
    const asc = th.dataset.asc !== '1'; th.dataset.asc = asc ? '1' : '0';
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
