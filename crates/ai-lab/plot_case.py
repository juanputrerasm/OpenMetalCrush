#!/usr/bin/env python3
"""Render an interactive SVG/HTML track drawing + truck-path animation from `ai-lab export` JSON.

Usage: python3 crates/ai-lab/plot_case.py ai-lab-out/arizona_dreaming.json ai-lab-out/arizona_dreaming_case.html
Emphasises SIT boxes with no model (`model` empty), which is the has_model collision-list case.
"""
import json
import math
import sys
from html import escape


def box_corners(b):
    px, _, pz = b["pos"]
    hx, _, hz = b["half"]
    m = b["matrix"]
    ax, az = m[0], m[2]
    bx, bz = m[6], m[8]
    pts = []
    for sx, sz in [(-1, -1), (1, -1), (1, 1), (-1, 1)]:
        pts.append((px + ax * hx * sx + bx * hz * sz, pz + az * hx * sx + bz * hz * sz))
    return pts


def arc_points(a, n=14):
    span = (a["exit"] - a["entry"]) % (2 * math.pi)
    if span > math.pi:
        span -= 2 * math.pi
    out = []
    for k in range(n + 1):
        ang = a["entry"] + span * k / n
        out.append((a["centre"][0] + a["radius"] * math.sin(ang), a["centre"][2] + a["radius"] * math.cos(ang)))
    return out


def course_polylines(d):
    out = []
    for seg in d["course"]:
        if seg["kind"] == "straight":
            out.append((seg["i"], [(seg["start"][0], seg["start"][2]), (seg["end"][0], seg["end"][2])], ((seg["start"][0] + seg["end"][0]) / 2, (seg["start"][2] + seg["end"][2]) / 2)))
        else:
            pts = arc_points(seg)
            mid = pts[len(pts) // 2]
            out.append((seg["i"], pts, mid))
    return out


class Panel:
    def __init__(self, name, width, height, xmin, xmax, zmin, zmax, pad=34):
        self.name, self.w, self.h = name, width, height
        self.xmin, self.xmax, self.zmin, self.zmax = xmin, xmax, zmin, zmax
        s = min((width - 2 * pad) / (xmax - xmin), (height - 2 * pad) / (zmax - zmin))
        self.scale = s
        w_used = (xmax - xmin) * s
        h_used = (zmax - zmin) * s
        self.ox = (width - w_used) / 2 - xmin * s
        self.oy = (height - h_used) / 2 + zmax * s

    def p(self, x, z):
        return (self.ox + x * self.scale, self.oy - z * self.scale)

    def pts_attr(self, pts):
        return " ".join(f"{self.p(x, z)[0]:.1f},{self.p(x, z)[1]:.1f}" for x, z in pts)

    def poly(self, pts, stroke, width=1.5, fill="none", opacity=1.0, dash=None, extra=""):
        dash_attr = f' stroke-dasharray="{dash}"' if dash else ""
        return f'<polygon points="{self.pts_attr(pts)}" fill="{fill}" stroke="{stroke}" stroke-width="{width}" opacity="{opacity}"{dash_attr} {extra}/>'

    def line(self, pts, stroke, width=1.5, opacity=1.0, dash=None, extra=""):
        dash_attr = f' stroke-dasharray="{dash}"' if dash else ""
        return f'<polyline points="{self.pts_attr(pts)}" fill="none" stroke="{stroke}" stroke-width="{width}" opacity="{opacity}" stroke-linejoin="round" stroke-linecap="round"{dash_attr} {extra}/>'

    def circle(self, x, z, r, fill, stroke="none", sw=0, opacity=1.0, extra=""):
        sx, sy = self.p(x, z)
        return f'<circle cx="{sx:.1f}" cy="{sy:.1f}" r="{r}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}" opacity="{opacity}"{extra}/>'

    def text(self, x, z, text, fill="#dfe8ff", size=11, anchor="middle", weight="normal", extra=""):
        sx, sy = self.p(x, z)
        return f'<text x="{sx + 5:.1f}" y="{sy - 5:.1f}" font-size="{size}" fill="{fill}" text-anchor="{anchor}" font-weight="{weight}" font-family="ui-monospace,Menlo,monospace" {extra}>{escape(str(text))}</text>'

    def static_svg(self, d, zoom=False):
        out = []
        # trajectory full path (faint)
        traj = [(p["pos"][0], p["pos"][2]) for p in d["trajectory"]]
        out.append(self.line(traj, "#38d996", 1.1, 0.28))
        # course segments
        for i, pts, mid in course_polylines(d):
            out.append(self.line(pts, "#7fb1ff", 2.1 if not zoom else 2.8, 0.75))
            if (not zoom and i % 4 == 0) or zoom:
                out.append(self.text(mid[0], mid[1], f"s{i}", "#8aa8d8", size=9 if not zoom else 11))
        # checkpoints (gate plane lines)
        for cp in d["checkpoints"]:
            cx, cz = cp["center"]
            hx = cp["half"][0]
            psi = cp["psi"]
            rx, rz = math.cos(psi), -math.sin(psi)
            a = (cx - rx * hx, cz - rz * hx)
            b = (cx + rx * hx, cz + rz * hx)
            out.append(self.line([a, b], "#5fe0ff", 1.4, 0.65, dash="5 4"))
            out.append(self.text(cx, cz, f"cp{cp['i'] + 1}", "#9be9ff", size=9 if not zoom else 11, weight="bold"))
        # boxes
        for b in d["boxes"]:
            if b["dynamic"]:
                continue
            model = b.get("model") or ""
            corners = box_corners(b)
            if model == "":
                continue  # model-less drawn on top later
            if model == "KCTUNNEL.BIN":
                out.append(self.poly(corners, "#ffb14a", 1.2, "rgba(255,177,74,0.10)", 0.7))
            else:
                out.append(self.poly(corners, "#6c7894", 0.6, "rgba(120,140,180,0.045)", 0.45))
        # model-less boxes (the has_model case) on top
        for b in d["boxes"]:
            if b["dynamic"]:
                continue
            model = b.get("model") or ""
            if model != "":
                continue
            corners = box_corners(b)
            out.append(self.poly(corners, "#ff4f6a", 2.4, "rgba(255,79,106,0.16)", 0.95))
            if not zoom or b["i"] in (246, 252, 253):
                out.append(self.text(b["pos"][0], b["pos"][2], f"box {b['i']} model=''", "#ff8b9c", size=11 if not zoom else 12, weight="bold"))
        if zoom:
            # annotate key boxes with full details
            for i, label in [(246, "box 246: model=''  x=2564.5 z=6366  half 5x30x32 ft"), (252, "box 252: model=''  x=5538 z=6962  half 32x40x5 ft")]:
                b = d["boxes"][i]
                out.append(self.text(b["pos"][0], b["pos"][2] - b["half"][2] * 0.1, label, "#ffd0d8", size=11, weight="bold"))
        return "".join(out)


def build_html(d):
    # Full map bounds: course + checkpoints + model-less boxes + tunnel-ish boxes
    xs, zs = [], []
    for seg in d["course"]:
        pts = [(seg["start"][0], seg["start"][2]), (seg["end"][0], seg["end"][2])] if seg["kind"] == "straight" else arc_points(seg)
        for x, z in pts:
            xs.append(x); zs.append(z)
    for cp in d["checkpoints"]:
        xs.append(cp["center"][0]); zs.append(cp["center"][1])
    for b in d["boxes"]:
        if (b.get("model") or "") == "" or b.get("model") == "KCTUNNEL.BIN":
            for x, z in box_corners(b):
                xs.append(x); zs.append(z)
    main = Panel("main", 1040, 760, min(xs) - 120, max(xs) + 120, min(zs) - 120, max(zs) + 120, pad=28)
    zoom_a = Panel("zooma", 480, 360, 2564 - 240, 2564 + 240, 6366 - 190, 6366 + 190, pad=24)
    zoom_b = Panel("zoomb", 480, 360, 5538 - 230, 5538 + 230, 6962 - 190, 6962 + 190, pad=24)

    panels = [
        ("main", main, "Full track + animated truck path (drag/zoom browser allowed)"),
        ("zooma", zoom_a, "Zoom: box 246 at seg 32 entrance (cp6 just north)"),
        ("zoomb", zoom_b, "Zoom: box 252 on seg 38"),
    ]
    svg_blocks = []
    panel_cfg = []
    for name, panel, title in panels:
        static = panel.static_svg(d, zoom=name != "main")
        svg = f'''
        <div class="panel">
          <div class="ptitle">{escape(title)}</div>
          <svg id="svg-{name}" viewBox="0 0 {panel.w} {panel.h}" width="100%" style="display:block;background:#0a1020;border-radius:12px;border:1px solid #223052">
            <defs><clipPath id="clip-{name}"><rect x="0" y="0" width="{panel.w}" height="{panel.h}"/></clipPath></defs>
            <g clip-path="url(#clip-{name})">
              {static}
              <polyline id="trail-{name}" points="" fill="none" stroke="#ffd166" stroke-width="3.2" stroke-linejoin="round" stroke-linecap="round" opacity="0.95"/>
              <circle id="truck-{name}" cx="-100" cy="-100" r="7" fill="#ff9f1c" stroke="#fff3d0" stroke-width="2"/>
            </g>
          </svg>
        </div>'''
        svg_blocks.append(svg)
        panel_cfg.append({"name": name, "w": panel.w, "h": panel.h, "scale": panel.scale, "ox": panel.ox, "oy": panel.oy})

    # all model-less boxes table with nearest segment
    def nearest_seg(x, z):
        best = (1e18, -1)
        for seg in d["course"]:
            pts = [(seg["start"][0], seg["start"][2]), (seg["end"][0], seg["end"][2])] if seg["kind"] == "straight" else arc_points(seg, 30)
            for a, b in zip(pts, pts[1:]):
                dx, dz = b[0] - a[0], b[1] - a[1]
                l2 = dx * dx + dz * dz
                u = 0.0 if l2 == 0 else max(0.0, min(1.0, ((x - a[0]) * dx + (z - a[1]) * dz) / l2))
                dd = math.hypot(x - (a[0] + dx * u), z - (a[1] + dz * u))
                if dd < best[0]:
                    best = (dd, seg["i"])
        return best

    empty_boxes = [b for b in d["boxes"] if (b.get("model") or "") == ""]
    rows = []
    for b in empty_boxes:
        dist, segi = nearest_seg(b["pos"][0], b["pos"][2])
        rows.append(
            f"<tr><td>{b['i']}</td><td>{b['pos'][0]:.1f}, {b['pos'][2]:.1f}</td><td>{b['half'][0]*2:.0f} × {b['half'][2]*2:.0f} ft</td>"
            f"<td>{b['half'][1]*2:.0f} ft</td><td>seg {segi} ({dist:.0f} ft)</td><td>{escape(str(b['model']))!r}</td></tr>"
        )

    events = d["events"]
    ev_rows = "".join(
        f"<tr><td>{e['t']:.1f}s</td><td>s{e['seg']}</td><td>cp{e['cp'] + 1}</td><td>{e['mph']:.1f}</td>"
        f"<td>{'YES' if e['heli'] else ''}</td><td>{'YES' if e['missed'] else ''}</td>"
        f"<td>{e['pos'][0]:.0f}, {e['pos'][1]:.0f}, {e['pos'][2]:.0f}</td></tr>"
        for e in events
    )
    traj_compact = [[round(p["pos"][0], 1), round(p["pos"][2], 1), round(p["t"], 2), round(p["mph"], 1), p["seg"], p["cp"], p["missed"], p["heli"]] for p in d["trajectory"]]
    max_t = traj_compact[-1][2]
    n_heli = sum(1 for e in events if e["heli"])
    n_miss = sum(1 for e in events if e["missed"])

    # highlight times for box246/box252: find closest trajectory sample to box centers
    def closest_t(x, z):
        best = (1e18, 0)
        for p in d["trajectory"]:
            dd = math.hypot(p["pos"][0] - x, p["pos"][2] - z)
            if dd < best[0]:
                best = (dd, p["t"])
        return best[1]

    t246 = closest_t(2564.5, 6366.0)
    t252 = closest_t(5538.0, 6962.0)

    html = r'''<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>ArizonaDreaming: model-less collision boxes (has_model case)</title>
<style>
:root{--bg:#080c18;--panel:#111a2e;--panel2:#18233c;--ink:#e8eefc;--muted:#8fa0c4;--red:#ff4f6a;--green:#38d996;--blue:#7fb1ff;--amber:#ffb14a;--cyan:#5fe0ff;--line:#223052}
*{box-sizing:border-box}body{margin:0;background:radial-gradient(circle at 20% 0%,#13203c,#080c18 55%);color:var(--ink);font-family:"Avenir Next","Segoe UI",system-ui,sans-serif}
header{padding:22px 28px 8px;display:flex;gap:16px;align-items:baseline;flex-wrap:wrap}
h1{margin:0;font-size:24px;letter-spacing:.01em}.sub{color:var(--muted);font-size:13px}
.wrap{padding:8px 24px 36px;display:grid;gap:16px}
.kpis{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:12px}
.kpi{background:var(--panel);border:1px solid var(--line);border-radius:14px;padding:12px 14px}
.kpi .lab{font-size:11px;text-transform:uppercase;letter-spacing:.1em;color:var(--muted)}.kpi .val{font-size:26px;font-weight:700;margin-top:3px}
.grid2{display:grid;grid-template-columns:1.6fr 1fr;gap:16px}@media(max-width:1100px){.grid2{grid-template-columns:1fr}}
.panel{background:var(--panel);border:1px solid var(--line);border-radius:16px;padding:12px 14px;min-width:0}
.ptitle{font-size:12px;color:var(--muted);margin-bottom:6px;letter-spacing:.02em}
.zooms{display:grid;grid-template-columns:1fr 1fr;gap:14px}@media(max-width:900px){.zooms{grid-template-columns:1fr}}
.controls{display:flex;gap:10px;align-items:center;flex-wrap:wrap;margin:10px 0 2px}
button{background:#1d2b4a;border:1px solid #36507f;color:var(--ink);border-radius:9px;padding:7px 12px;font-size:13px;cursor:pointer}
button:hover{background:#263a63}input[type=range]{flex:1;min-width:180px;accent-color:#ffb14a}
select{background:#1d2b4a;border:1px solid #36507f;color:var(--ink);border-radius:8px;padding:6px 8px}
.readout{font-family:ui-monospace,Menlo,monospace;font-size:13px;background:var(--panel2);padding:8px 10px;border-radius:9px;margin-top:8px;display:flex;gap:16px;flex-wrap:wrap}
.legend{display:flex;gap:14px;flex-wrap:wrap;font-size:12px;color:var(--muted);margin-top:8px}
.sw{display:inline-block;width:12px;height:12px;border-radius:3px;margin-right:5px;vertical-align:middle}
table{width:100%;border-collapse:collapse;font-size:12px}th{text-align:left;color:var(--muted);padding:6px 6px;border-bottom:1px solid var(--line);position:sticky;top:0;background:var(--panel)}
td{padding:5px 6px;border-bottom:1px solid #1a2540;font-variant-numeric:tabular-nums}
.code{background:#0b1224;border:1px solid #263455;border-radius:10px;padding:10px 12px;font-family:ui-monospace,Menlo,monospace;font-size:11.5px;line-height:1.55;overflow:auto;white-space:pre;color:#cfe0ff}
.note{font-size:12.5px;color:#c3d0ea;line-height:1.5}.note b{color:#fff}.tag{display:inline-block;padding:2px 7px;border-radius:99px;font-size:11px;background:rgba(255,79,106,.16);color:#ff9caf;border:1px solid rgba(255,79,106,.4)}
.tablewrap{max-height:310px;overflow:auto;border-radius:8px}
</style></head><body>
<header><h1>ArizonaDreaming · the model-less collision box (<code>has_model</code>) case</h1><span class="sub">headless ai-lab export · top-down drawing + animated truck path</span></header>
<div class="wrap">
<div class="kpis" id="kpis"></div>
<div class="grid2">
  <div class="panel">
    <div id="main"><div class="ptitle">Full track + animated truck path</div>
      <svg id="svg-main" viewBox="0 0 1040 760" width="100%" style="display:block;background:#0a1020;border-radius:12px;border:1px solid #223052">
        <defs><clipPath id="clip-main"><rect x="0" y="0" width="1040" height="760"/></clipPath></defs>
        <g clip-path="url(#clip-main)">
          __STATIC_MAIN__
          <polyline id="trail-main" points="" fill="none" stroke="#ffd166" stroke-width="3.2" stroke-linejoin="round" stroke-linecap="round" opacity="0.95"/>
          <circle id="truck-main" cx="-100" cy="-100" r="7" fill="#ff9f1c" stroke="#fff3d0" stroke-width="2"/>
        </g>
      </svg>
      <div class="controls">
        <button id="play">▶ Play</button>
        <button id="j246">Jump to box 246 (t≈__T246__s)</button>
        <button id="j252">Jump to box 252 (t≈__T252__s)</button>
        <select id="speed">
          <option value="5">5×</option><option value="20" selected>20×</option><option value="60">60×</option><option value="120">120×</option>
        </select>
        <input id="scrub" type="range" min="0" max="__MAXT__" step="0.1" value="0">
      </div>
      <div class="readout"><span id="rtime">t=0.0s</span><span id="rspeed">0 MPH</span><span id="rseg">seg 0</span><span id="rcp">cp 0</span><span id="revent">—</span></div>
      <div class="legend">
        <span><i class="sw" style="background:#7fb1ff"></i>course segments</span>
        <span><i class="sw" style="background:#5fe0ff"></i>checkpoint gate line</span>
        <span><i class="sw" style="background:#ff4f6a"></i>box with model='' (invisible, model-less)</span>
        <span><i class="sw" style="background:#ffb14a"></i>KCTUNNEL.BIN model box</span>
        <span><i class="sw" style="background:#38d996"></i>full recorded path</span>
        <span><i class="sw" style="background:#ffd166"></i>animated trail</span>
      </div>
    </div>
  </div>
  <div class="panel">
    <div class="ptitle">What happened</div>
    <div class="note">
      <p>This single-truck run with the final tuned profile finishes <b>314.9 s</b> at <b>62.2 MPH</b> with
      <b>0 missed checkpoints</b> and <b>0 helicopter rescues</b>. On the way it drives straight through the footprint of
      <b>box 246</b> and <b>box 252</b> (red).</p>
      <p>Those boxes are SIT type 0, mass 0, <b>model = ""</b> (empty model name). In retail MTM2 a computer truck only
      brings a box into the frame's collision list if it has a model (except type 11 / checkpoint footprints):
      <span class="tag">listed_by_computer_truck(0, false, 0) = false</span>.</p>
      <p>The Rust port's init carries the empty model name as JSON <code>""</code>, which deserialised into
      <code>Some("")</code>. The old check <code>has_model = b0.model_name.is_some()</code> returned <b>true</b>, so
      invisible model-less blockers were brought into collision, and the AI's obstacle avoidance steered around them
      (ArizonaDreaming has <b>9</b> such boxes). Fix: require a non-empty model name, treat autopilot truck 0 as a
      computer truck in <code>brings_in</code>, and skip non-listed boxes in <code>obstacles_for</code>.</p>
      <p>The animation trail also passes <b>cp6</b> (giant 400×80 ft gate, 111 ft off the segment line) and all other checkpoints in order (checkpoints are numbered from 1 as in the game).</p>
    </div>
    <div class="ptitle" style="margin-top:12px">All model-less boxes on this level</div>
    <div class="tablewrap"><table><thead><tr><th>box</th><th>pos (x,z)</th><th>footprint</th><th>height</th><th>nearest course</th><th>model</th></tr></thead><tbody>__BOXROWS__</tbody></table></div>
  </div>
</div>
<div class="zooms">
  <div class="panel"><div class="ptitle">Zoom: box 246 at seg 32 entrance (cp6 just north)</div>
    <svg id="svg-zooma" viewBox="0 0 480 360" width="100%" style="display:block;background:#0a1020;border-radius:12px;border:1px solid #223052">
      <defs><clipPath id="clip-zooma"><rect x="0" y="0" width="480" height="360"/></clipPath></defs>
      <g clip-path="url(#clip-zooma)">__STATIC_ZOOMA__
        <polyline id="trail-zooma" points="" fill="none" stroke="#ffd166" stroke-width="4" stroke-linejoin="round" stroke-linecap="round"/>
        <circle id="truck-zooma" cx="-100" cy="-100" r="8" fill="#ff9f1c" stroke="#fff3d0" stroke-width="2"/>
      </g>
    </svg>
  </div>
  <div class="panel"><div class="ptitle">Zoom: box 252 on seg 38</div>
    <svg id="svg-zoomb" viewBox="0 0 480 360" width="100%" style="display:block;background:#0a1020;border-radius:12px;border:1px solid #223052">
      <defs><clipPath id="clip-zoomb"><rect x="0" y="0" width="480" height="360"/></clipPath></defs>
      <g clip-path="url(#clip-zoomb)">__STATIC_ZOOMB__
        <polyline id="trail-zoomb" points="" fill="none" stroke="#ffd166" stroke-width="4" stroke-linejoin="round" stroke-linecap="round"/>
        <circle id="truck-zoomb" cx="-100" cy="-100" r="8" fill="#ff9f1c" stroke="#fff3d0" stroke-width="2"/>
      </g>
    </svg>
  </div>
</div>
<div class="panel"><div class="ptitle">Checkpoint / event timeline</div>
  <div class="tablewrap"><table><thead><tr><th>time</th><th>segment</th><th>next checkpoint</th><th>MPH</th><th>heli</th><th>missed</th><th>pos (x,y,z)</th></tr></thead><tbody>__EVROWS__</tbody></table></div>
</div>
</div>
<script>
const TRAJ = __TRAJ__;
const PANELS = __PANELS__;
const MAXT = __MAXT__;
const T246 = __T246__;
const T252 = __T252__;
const $ = id => document.getElementById(id);
let simT = 0, playing = false, lastWall = null;

// Nearest trajectory index by time
function idxAt(t) {
  let lo = 0, hi = TRAJ.length - 1;
  while (lo < hi) { const mid = (lo + hi) >> 1; if (TRAJ[mid][2] < t) lo = mid + 1; else hi = mid; }
  return lo;
}
function panelXY(p, x, z) { return [p.ox + x * p.scale, p.oy - z * p.scale]; }
function draw() {
  const i = idxAt(simT);
  const pt = TRAJ[i];
  for (const p of PANELS) {
    const trail = $('trail-' + p.name);
    // sample trail every 2 points up to i for speed, always include current
    let pts = [];
    for (let k = 0; k <= i; k += 2) {
      const q = panelXY(p, TRAJ[k][0], TRAJ[k][1]);
      pts.push(q[0].toFixed(1) + ',' + q[1].toFixed(1));
    }
    const cur = panelXY(p, pt[0], pt[1]);
    pts.push(cur[0].toFixed(1) + ',' + cur[1].toFixed(1));
    trail.setAttribute('points', pts.join(' '));
    const truck = $('truck-' + p.name);
    const inside = cur[0] >= -5 && cur[0] <= p.w + 5 && cur[1] >= -5 && cur[1] <= p.h + 5;
    if (inside && pt[2] > 0) { truck.setAttribute('cx', cur[0]); truck.setAttribute('cy', cur[1]); truck.style.display = ''; }
    else { truck.style.display = 'none'; }
  }
  $('rtime').textContent = 't=' + pt[2].toFixed(1) + 's';
  $('rspeed').textContent = pt[3].toFixed(1) + ' MPH';
  $('rseg').textContent = 'seg ' + pt[4];
  $('rcp').textContent = 'next cp ' + (pt[5] + 1);
  $('revent').textContent = pt[6] ? 'MISSED' : (pt[7] ? 'HELICOPTER' : '—');
  $('scrub').value = simT;
  // enable/disable jump button highlighting
}
function frame(ts) {
  if (lastWall === null) lastWall = ts;
  const dt = Math.min(0.1, (ts - lastWall) / 1000);
  lastWall = ts;
  if (playing) {
    simT += dt * parseFloat($('speed').value);
    if (simT >= MAXT) { simT = MAXT; playing = false; $('play').textContent = '▶ Play'; }
    draw();
  }
  requestAnimationFrame(frame);
}
$('play').onclick = () => { if (simT >= MAXT) simT = 0; playing = !playing; $('play').textContent = playing ? '⏸ Pause' : '▶ Play'; lastWall = null; };
$('scrub').oninput = e => { simT = parseFloat(e.target.value); playing = false; $('play').textContent = '▶ Play'; draw(); };
$('j246').onclick = () => { simT = Math.max(0, T246 - 1.5); playing = false; $('play').textContent = '▶ Play'; draw(); };
$('j252').onclick = () => { simT = Math.max(0, T252 - 1.5); playing = false; $('play').textContent = '▶ Play'; draw(); };
$('speed').onchange = () => { lastWall = null; };

// KPIs
$('kpis').innerHTML = `
 <div class="kpi"><div class="lab">Result</div><div class="val" style="color:var(--green)">314.9 s</div><div class="sub">62.2 MPH average · finished</div></div>
 <div class="kpi"><div class="lab">Helicopter rescues</div><div class="val">__NHELI__</div><div class="sub">0 missed checkpoints</div></div>
 <div class="kpi"><div class="lab">Model-less boxes</div><div class="val" style="color:var(--red)">__NEMPTY__</div><div class="sub">of __NBOXES__ total SIT boxes</div></div>
 <div class="kpi"><div class="lab">Race grid</div><div class="val">64 segs · 20 cps</div><div class="sub">course length 28,713 ft</div></div>`;

// start paused at t=0
draw();
requestAnimationFrame(frame);
</script></body></html>'''

    html = html.replace("__STATIC_MAIN__", main.static_svg(d, zoom=False))
    html = html.replace("__STATIC_ZOOMA__", zoom_a.static_svg(d, zoom=True))
    html = html.replace("__STATIC_ZOOMB__", zoom_b.static_svg(d, zoom=True))
    html = html.replace("__BOXROWS__", "".join(rows))
    html = html.replace("__EVROWS__", ev_rows)
    html = html.replace("__MAXT__", f"{max_t:.1f}")
    html = html.replace("__T246__", f"{t246:.1f}")
    html = html.replace("__T252__", f"{t252:.1f}")
    html = html.replace("__TRAJ__", json.dumps(traj_compact))
    html = html.replace("__PANELS__", json.dumps(panel_cfg))
    html = html.replace("__NHELI__", str(n_heli))
    html = html.replace("__NEMPTY__", str(len(empty_boxes)))
    html = html.replace("__NBOXES__", str(len(d["boxes"])))
    # replace JS constants that appear multiple times (jump labels use T246/T252 in HTML too)
    html = html.replace("__T246__", f"{t246:.1f}").replace("__T252__", f"{t252:.1f}")
    return html


if __name__ == "__main__":
    src, dst = sys.argv[1], sys.argv[2]
    data = json.load(open(src))
    out = build_html(data)
    open(dst, "w").write(out)
    print(f"wrote {dst} ({len(out)} bytes)")
