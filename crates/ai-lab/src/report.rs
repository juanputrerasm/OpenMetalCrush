//! Self-contained HTML dashboard for ai-lab results: completion rate, speed in MPH, failure classes, history.

use crate::{RunFile, TrackResult};
use std::path::Path;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn history_json(path: Option<&Path>) -> String {
    let mut rows = Vec::new();
    if let Some(p) = path {
        if let Ok(text) = std::fs::read_to_string(p) {
            for line in text.lines() {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                    rows.push(v);
                }
            }
        }
    }
    serde_json::to_string(&rows).unwrap_or_else(|_| "[]".into())
}

fn failure_classes(results: &[TrackResult]) -> Vec<(String, usize)> {
    let mut m = std::collections::BTreeMap::<String, usize>::new();
    for r in results {
        if r.status != "finished" {
            let key = if r.failure.is_empty() { "unknown".to_string() } else { r.failure.clone() };
            *m.entry(key).or_insert(0) += 1;
        }
    }
    let mut v: Vec<_> = m.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v
}

pub fn write_report(out: &RunFile, path: &Path, history: Option<&Path>) {
    let hist = history_json(history);
    let data = serde_json::to_string(out).unwrap_or_else(|_| "{}".into());
    let classes = failure_classes(&out.results);
    let class_bars: String = {
        let max = classes.iter().map(|c| c.1).max().unwrap_or(1).max(1) as f64;
        classes
            .iter()
            .map(|(k, n)| {
                let w = (*n as f64 / max * 100.0).round();
                format!(
                    "<div class=\"fail-row\"><span class=\"fail-name\">{}</span><span class=\"fail-track\"><span class=\"fail-fill\" style=\"width:{w}%\"></span></span><span class=\"fail-n\">{}</span></div>",
                    esc(k),
                    n
                )
            })
            .collect()
    };
    let rows: String = {
        let mut rs: Vec<&TrackResult> = out.results.iter().collect();
        rs.sort_by(|a, b| b.truck.avg_mph.partial_cmp(&a.truck.avg_mph).unwrap_or(std::cmp::Ordering::Equal));
        rs.iter()
            .map(|r| {
                let cls = if r.status == "finished" { "ok" } else { "bad" };
                let status = if r.status == "finished" { "FINISHED" } else if r.status == "error" { "ERROR" } else { "FAILED" };
                let note = if let Some(e) = &r.error { esc(e) } else { esc(&r.failure) };
                format!(
                    "<tr class=\"{cls}\"><td>{}</td><td>{status}</td><td class=\"num\">{:.1}</td><td class=\"num\">{:.1}</td><td class=\"num\">{:.1}</td><td class=\"num\">{:.2}</td><td class=\"num\">{:.2}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{:.0}</td><td class=\"num\">{:.0}</td><td class=\"num\">{:.0}</td><td>{}</td></tr>",
                    esc(&r.track),
                    r.truck.avg_mph,
                    r.truck.top_mph,
                    r.course_ft / 5280.0,
                    r.truck.best_lap,
                    r.truck.race_time,
                    r.truck.missed_events,
                    r.truck.heli_events,
                    r.truck.stuck_s,
                    r.truck.air_s,
                    r.truck.distance_ft / 5280.0,
                    note
                )
            })
            .collect()
    };
    let html = format!(
        r##"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>OMC AI Lab Dashboard</title>
<style>
:root{{--bg:#0b1020;--panel:#131a2e;--panel2:#1a2340;--ink:#e8eefc;--muted:#8fa0c4;--green:#38d996;--red:#ff5d73;--amber:#ffc857;--blue:#5aa9ff;--violet:#b28dff;--line:#27324f}}
*{{box-sizing:border-box}} body{{margin:0;background:linear-gradient(180deg,#080c18,#0b1020 40%,#0d1428);color:var(--ink);font-family:"Avenir Next","Segoe UI",system-ui,sans-serif}}
header{{padding:28px 32px 8px;display:flex;align-items:baseline;gap:18px;flex-wrap:wrap}}
h1{{margin:0;font-size:28px;letter-spacing:.02em}} .sub{{color:var(--muted);font-size:14px}}
.wrap{{padding:8px 32px 48px;display:grid;gap:20px}}
.kpis{{display:grid;grid-template-columns:repeat(auto-fit,minmax(200px,1fr));gap:16px}}
.kpi{{background:var(--panel);border:1px solid var(--line);border-radius:16px;padding:18px 20px;position:relative;overflow:hidden}}
.kpi .label{{color:var(--muted);font-size:12px;text-transform:uppercase;letter-spacing:.12em}}
.kpi .value{{font-size:40px;font-weight:700;margin-top:6px;font-variant-numeric:tabular-nums}}
.kpi .hint{{color:var(--muted);font-size:12px;margin-top:4px}}
.kpi::after{{content:"";position:absolute;right:-30px;top:-30px;width:110px;height:110px;border-radius:50%;background:radial-gradient(circle,rgba(90,169,255,.18),transparent 70%)}}
.grid2{{display:grid;grid-template-columns:1.15fr .85fr;gap:20px}}
.grid2b{{display:grid;grid-template-columns:1fr 1fr;gap:20px}}
@media(max-width:1100px){{.grid2,.grid2b{{grid-template-columns:1fr}}}}
.panel{{background:var(--panel);border:1px solid var(--line);border-radius:18px;padding:18px 20px;min-width:0}}
.panel h2{{margin:0 0 10px;font-size:16px;letter-spacing:.03em;color:#cfdcff}} .panel .desc{{color:var(--muted);font-size:12px;margin-bottom:12px}}
svg text{{fill:var(--ink);font-family:inherit}}
.chart{{width:100%;height:auto;display:block}}
.legend{{display:flex;gap:16px;flex-wrap:wrap;font-size:12px;color:var(--muted);margin:8px 0}}
.dot{{display:inline-block;width:10px;height:10px;border-radius:50%;margin-right:6px;vertical-align:middle}}
.fail-row{{display:grid;grid-template-columns:220px 1fr 44px;gap:10px;align-items:center;margin:7px 0;font-size:13px}}
.fail-track{{height:14px;background:var(--panel2);border-radius:7px;overflow:hidden}}
.fail-fill{{display:block;height:100%;background:linear-gradient(90deg,#ff5d73,#ffc857);border-radius:7px}}
.fail-n{{text-align:right;font-variant-numeric:tabular-nums;color:var(--muted)}}
table{{width:100%;border-collapse:collapse;font-size:12.5px}}
th{{text-align:left;color:var(--muted);font-weight:600;padding:8px 8px;border-bottom:1px solid var(--line);position:sticky;top:0;background:var(--panel);cursor:pointer;user-select:none;white-space:nowrap}}
td{{padding:7px 8px;border-bottom:1px solid #1c2540}} td.num,th.num{{text-align:right;font-variant-numeric:tabular-nums}}
tr.ok td:nth-child(2){{color:var(--green);font-weight:700}} tr.bad td:nth-child(2){{color:var(--red);font-weight:700}}
.tablewrap{{max-height:640px;overflow:auto;border-radius:10px}}
.tiles{{display:grid;grid-template-columns:repeat(auto-fill,minmax(164px,1fr));gap:10px}}
.tile{{border-radius:12px;padding:10px 12px;background:var(--panel2);border:1px solid var(--line)}}
.tile .tn{{font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;color:#d7e2ff}}
.tile .tm{{font-size:22px;font-weight:700;font-variant-numeric:tabular-nums;margin-top:3px}}
.tile .tf{{font-size:11px;color:var(--muted);margin-top:2px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}}
.tile.ok{{border-color:rgba(56,217,150,.5)}} .tile.bad{{border-color:rgba(255,93,115,.5)}}
.foot{{color:var(--muted);font-size:12px;padding:0 32px 24px}}
.htable{{width:100%;border-collapse:collapse;font-size:11.5px;margin-top:10px}} .htable td,.htable th{{padding:4px 6px;border-bottom:1px solid #1c2540}}
.mini{{font-size:11px;color:var(--muted)}}
</style></head><body>
<header><h1>OMC AI Lab</h1><span class="sub" id="runlabel"></span></header>
<div class="wrap">
<div class="kpis" id="kpis"></div>
<div class="grid2">
  <div class="panel"><h2>Completion rate &amp; speed by track</h2><div class="desc">Each bar is one track, sorted by average speed in MPH. Green = finished, red = failed. Dashed line = mean speed of finished tracks.</div>
    <div class="legend"><span><i class="dot" style="background:var(--green)"></i>Finished</span><span><i class="dot" style="background:var(--red)"></i>Failed</span><span><i class="dot" style="background:var(--amber)"></i>Mean speed</span></div>
    <div id="speedchart"></div>
  </div>
  <div class="panel"><h2>Completion gauge</h2><div class="desc">How many tracks the AI can finish (truck 0).</div><div id="gauge"></div>
    <h2 style="margin-top:14px">Speed distribution (MPH)</h2><div id="hist"></div>
  </div>
</div>
<div class="grid2b">
  <div class="panel"><h2>Speed vs track length</h2><div class="desc">Average MPH against course length in miles. Marks show every track; the pattern shows whether long tracks are slower.</div><div id="scatter"></div></div>
  <div class="panel"><h2>Progress over runs</h2><div class="desc">Completion rate (green, left axis) and mean speed MPH (blue, right axis) across experiments.</div><div id="history"></div></div>
</div>
<div class="grid2">
  <div class="panel"><h2>Failure classes</h2><div class="desc">Simple fixes that fix a whole class beat special cases.</div>{class_bars}</div>
  <div class="panel"><h2>Failure fingerprints</h2><div class="desc">Failed tracks: time stuck (x) against helicopter rescues (y); bubble size = missed checkpoints. Top-right means stuck and rescued.</div><div id="fails"></div></div>
</div>
<div class="panel"><h2>Every track</h2><div class="desc">Click a column heading to sort. Avg MPH = course distance / lap time; Miles = course length / 5280.</div><div class="tablewrap"><table id="tracks"><thead><tr><th>Track</th><th>Status</th><th class="num">Avg MPH</th><th class="num">Top MPH</th><th class="num">Miles</th><th class="num">Best lap s</th><th class="num">Race s</th><th class="num">Missed</th><th class="num">Heli</th><th class="num">Stuck s</th><th class="num">Air s</th><th class="num">Driven mi</th><th>Class / error</th></tr></thead><tbody>{rows}</tbody></table></div></div>
<div class="panel"><h2>Track tiles</h2><div class="desc">At a glance: every track's finish and speed.</div><div class="tiles" id="tiles"></div></div>
</div>
<div class="foot" id="foot"></div>
<script>
const DATA = {data};
const HISTORY = {hist};
const $ = id => document.getElementById(id);
const fmt = (x,d=1) => (x||0).toFixed(d);
const esc = s => String(s??"").replace(/[&<>"]/g,c=>({{"&":"&amp;","<":"&lt;",">":"&gt;","\"":"&quot;"}}[c]));
$("runlabel").textContent = `${{DATA.meta.label}} · rules ${{DATA.meta.rules}} · difficulty ${{DATA.meta.difficulty}} · ai speed ${{DATA.meta.ai_speed}}% · ${{DATA.results.length}} tracks`;
const total = DATA.results.length, fin = DATA.finished, fail = total-fin;
const done = DATA.results.filter(r=>r.status==="finished");
const avgAll = done.map(r=>r.truck.avg_mph);
const fastest = done.slice().sort((a,b)=>b.truck.avg_mph-a.truck.avg_mph)[0];
$("kpis").innerHTML = `
 <div class="kpi"><div class="label">Completion rate</div><div class="value" style="color:var(--green)">${{fmt(DATA.completion_rate*100,1)}}%</div><div class="hint">${{fin}} / ${{total}} tracks finished · field avg ${{fmt((DATA.all_finished_avg||0)*100,1)}}% per truck</div></div>
 <div class="kpi"><div class="label">Mean speed (finished)</div><div class="value" style="color:var(--blue)">${{fmt(DATA.mean_mph,1)}} <span style="font-size:16px;color:var(--muted)">MPH</span></div><div class="hint">median ${{fmt(DATA.median_mph,1)}} MPH</div></div>
 <div class="kpi"><div class="label">Fastest track</div><div class="value" style="font-size:28px">${{avgAll.length?fmt(Math.max(...avgAll),1)+" MPH":"—"}}</div><div class="hint">${{fastest?esc(fastest.track):"—"}}</div></div>
 <div class="kpi"><div class="label">Failures</div><div class="value" style="color:var(--red)">${{fail}}</div><div class="hint">${{new Set(DATA.results.filter(r=>r.status!=="finished").map(r=>r.failure)).size}} failure classes</div></div>`;

// Speed chart (vertical bars)
(function(){{
 const R = DATA.results.slice().sort((a,b)=>b.truck.avg_mph-a.truck.avg_mph);
 const W=900,H=370,padL=44,padR=12,padT=18,padB=132;
 const max = Math.max(10, ...R.map(r=>r.truck.avg_mph), DATA.mean_mph)*1.12;
 const iw=W-padL-padR, ih=H-padT-padB, bw=iw/Math.max(1,R.length);
 let s=`<svg class="chart" viewBox="0 0 ${{W}} ${{H}}">`;
 for(let k=0;k<=4;k++){{const y=padT+ih-ih*k/4; s+=`<line x1="${{padL}}" x2="${{W-padR}}" y1="${{y}}" y2="${{y}}" stroke="#27324f" stroke-width="1"/><text x="${{padL-6}}" y="${{y+4}}" text-anchor="end" font-size="11" fill="#8fa0c4">${{fmt(max*k/4,0)}}</text>`;}}
 R.forEach((r,i)=>{{
   const v=r.truck.avg_mph, h=Math.max(1, ih*v/max), x=padL+i*bw+bw*0.12, y=padT+ih-h;
   const col=r.status==="finished"?"#38d996":"#ff5d73";
   s+=`<rect x="${{x}}" y="${{y}}" width="${{bw*0.76}}" height="${{h}}" rx="2" fill="${{col}}" opacity="0.9"><title>${{esc(r.track)}} — ${{fmt(v,1)}} MPH — ${{r.status}}${{r.failure?" ("+esc(r.failure)+")":""}}</title></rect>`;
   const label=r.track.replace(/^.*\//,"");
   s+=`<text transform="translate(${{x+bw*0.38}},${{padT+ih+8}}) rotate(-58)" font-size="9.5" fill="#b8c6e6">${{esc(label)}}</text>`;
 }});
 const my = padT+ih-ih*Math.min(DATA.mean_mph,max)/max;
 s+=`<line x1="${{padL}}" x2="${{W-padR}}" y1="${{my}}" y2="${{my}}" stroke="#ffc857" stroke-width="1.5" stroke-dasharray="5 4"/>`;
 s+=`<text x="${{W-padR}}" y="${{my-5}}" text-anchor="end" font-size="11" fill="#ffc857">mean ${{fmt(DATA.mean_mph,1)}} MPH</text>`;
 s+=`<text x="12" y="${{padT+ih/2}}" transform="rotate(-90 12 ${{padT+ih/2}})" text-anchor="middle" font-size="11" fill="#8fa0c4">MPH</text></svg>`;
 $("speedchart").innerHTML=s;
}})();

// Gauge
(function(){{
 const pct=Math.max(0,Math.min(1,DATA.completion_rate));
 const r=82,c=2*Math.PI*r, off=c*(1-pct);
 $("gauge").innerHTML=`<svg class="chart" viewBox="0 0 320 190" style="max-height:190px">
  <circle cx="160" cy="102" r="${{r}}" fill="none" stroke="#27324f" stroke-width="22"/>
  <circle cx="160" cy="102" r="${{r}}" fill="none" stroke="#38d996" stroke-width="22" stroke-linecap="round" stroke-dasharray="${{c}}" stroke-dashoffset="${{off}}" transform="rotate(-90 160 102)"/>
  <text x="160" y="100" text-anchor="middle" font-size="40" font-weight="700">${{fmt(DATA.completion_rate*100,1)}}%</text>
  <text x="160" y="126" text-anchor="middle" font-size="13" fill="#8fa0c4">${{fin}} of ${{total}} tracks</text></svg>`;
}})();

// Speed histogram
(function(){{
 const vals=done.map(r=>r.truck.avg_mph);
 const W=340,H=150,padL=30,padB=24,padT=8,padR=8;
 if(vals.length===0){{$("hist").innerHTML='<div class="desc">No finished tracks yet.</div>'; return;}}
 const hi=Math.max(20,Math.ceil(Math.max(...vals)/10)*10), lo=0, bins=8;
 const counts=new Array(bins).fill(0);
 vals.forEach(v=>{{const b=Math.min(bins-1,Math.floor((v-lo)/(hi-lo)*bins)); counts[b]++;}});
 const mx=Math.max(...counts), iw=W-padL-padR, ih=H-padT-padB, bw=iw/bins;
 let s=`<svg class="chart" viewBox="0 0 ${{W}} ${{H}}">`;
 counts.forEach((c,i)=>{{const h=ih*c/mx; const x=padL+i*bw; s+=`<rect x="${{x+2}}" y="${{padT+ih-h}}" width="${{bw-4}}" height="${{h}}" rx="2" fill="#5aa9ff" opacity=".85"><title>${{fmt(lo+i*(hi-lo)/bins,0)}}-${{fmt(lo+(i+1)*(hi-lo)/bins,0)}} MPH: ${{c}}</title></rect>`;}});
 for(let k=0;k<=4;k++){{const v=lo+(hi-lo)*k/4, x=padL+iw*k/4; s+=`<text x="${{x}}" y="${{H-6}}" text-anchor="middle" font-size="10" fill="#8fa0c4">${{fmt(v,0)}}</text>`;}}
 s+=`<text x="${{W/2}}" y="${{H-0.5}}" text-anchor="middle" font-size="10" fill="#8fa0c4" dy="-2">MPH</text></svg>`;
 $("hist").innerHTML=s;
}})();

// Speed vs track length scatter
(function(){{
 const R=DATA.results;
 const W=560,H=260,padL=44,padR=16,padT=14,padB=34;
 const iw=W-padL-padR, ih=H-padT-padB;
 const maxX=Math.max(0.5,...R.map(r=>r.course_ft/5280))*1.08;
 const maxY=Math.max(20,...R.map(r=>r.truck.avg_mph))*1.1;
 let s=`<svg class="chart" viewBox="0 0 ${{W}} ${{H}}">`;
 for(let k=0;k<=4;k++){{const y=padT+ih-ih*k/4; s+=`<line x1="${{padL}}" x2="${{W-padR}}" y1="${{y}}" y2="${{y}}" stroke="#27324f"/><text x="${{padL-5}}" y="${{y+4}}" text-anchor="end" font-size="10" fill="#8fa0c4">${{fmt(maxY*k/4,0)}}</text>`;}}
 for(let k=0;k<=4;k++){{const x=padL+iw*k/4; s+=`<line x1="${{x}}" x2="${{x}}" y1="${{padT}}" y2="${{padT+ih}}" stroke="#1c2540"/><text x="${{x}}" y="${{H-12}}" text-anchor="middle" font-size="10" fill="#8fa0c4">${{fmt(maxX*k/4,1)}}</text>`;}}
 const tet=(x)=>padT+ih-(x.truck.avg_mph/maxY)*ih, texx=(x)=>padL+(x.course_ft/5280/maxX)*iw;
 R.forEach(r=>{{
   const cx=texx(r), cy=tet(r), ok=r.status==="finished";
   const col=ok?"#38d996":"#ff5d73";
   s+=`<circle cx="${{cx.toFixed(1)}}" cy="${{cy.toFixed(1)}}" r="${{ok?5:6}}" fill="${{col}}" opacity="0.82" stroke="#0b1020" stroke-width="1"><title>${{esc(r.track)}} — ${{fmt(r.course_ft/5280,2)}} mi — ${{fmt(r.truck.avg_mph,1)}} MPH — ${{r.status}}</title></circle>`;
 }});
 s+=`<text x="${{W/2}}" y="${{H-1}}" text-anchor="middle" font-size="10" fill="#8fa0c4">course length (miles)</text>`;
 s+=`<text x="11" y="${{padT+ih/2}}" transform="rotate(-90 11 ${{padT+ih/2}})" text-anchor="middle" font-size="10" fill="#8fa0c4">avg MPH</text></svg>`;
 $("scatter").innerHTML=s;
}})();

// Failure fingerprints
(function(){{
 const F=DATA.results.filter(r=>r.status!=="finished");
 const W=460,H=240,padL=44,padR=14,padT=14,padB=34;
 if(F.length===0){{$("fails").innerHTML='<div class="desc">No failed tracks. Every track finished.</div>'; return;}}
 const iw=W-padL-padR, ih=H-padT-padB;
 const maxX=Math.max(30,...F.map(r=>r.truck.stuck_s))*1.1;
 const maxY=Math.max(2,...F.map(r=>r.truck.heli_events))*1.15;
 let s=`<svg class="chart" viewBox="0 0 ${{W}} ${{H}}">`;
 for(let k=0;k<=4;k++){{const y=padT+ih-ih*k/4; s+=`<line x1="${{padL}}" x2="${{W-padR}}" y1="${{y}}" y2="${{y}}" stroke="#27324f"/><text x="${{padL-5}}" y="${{y+4}}" text-anchor="end" font-size="10" fill="#8fa0c4">${{fmt(maxY*k/4,1)}}</text>`;}}
 F.forEach(r=>{{
   const x=padL+(r.truck.stuck_s/maxX)*iw, y=padT+ih-(r.truck.heli_events/maxY)*ih;
   const rad=4+Math.min(10,r.truck.missed_events*2.5);
   s+=`<circle cx="${{x.toFixed(1)}}" cy="${{y.toFixed(1)}}" r="${{rad}}" fill="#ff5d73" opacity="0.6" stroke="#ffc857" stroke-width="1"><title>${{esc(r.track)}} — ${{esc(r.failure)}} — stuck ${{fmt(r.truck.stuck_s,0)}}s — heli ${{r.truck.heli_events}} — missed ${{r.truck.missed_events}}</title></circle>`;
 }});
 s+=`<text x="${{W/2}}" y="${{H-3}}" text-anchor="middle" font-size="10" fill="#8fa0c4">stuck seconds</text>`;
 s+=`<text x="11" y="${{padT+ih/2}}" transform="rotate(-90 11 ${{padT+ih/2}})" text-anchor="middle" font-size="10" fill="#8fa0c4">heli rescues</text></svg>`;
 $("fails").innerHTML=s;
}})();

// History chart
(function(){{
 const H=HISTORY||[];
 if(H.length<1){{$("history").innerHTML='<div class="desc">No history yet. Each run appends a row.</div>'; return;}}
 const W=520,Ht=190,padL=38,padR=38,padT=14,padB=44, iw=W-padL-padR, ih=Ht-padT-padB;
 let s=`<svg class="chart" viewBox="0 0 ${{W}} ${{Ht}}">`;
 for(let k=0;k<=4;k++){{const y=padT+ih-ih*k/4; s+=`<line x1="${{padL}}" x2="${{W-padR}}" y1="${{y}}" y2="${{y}}" stroke="#27324f"/><text x="${{padL-4}}" y="${{y+4}}" text-anchor="end" font-size="10" fill="#8fa0c4">${{k*25}}%</text>`;}}
 const maxMph=Math.max(10,...H.map(h=>h.mean_mph||0));
 const xs=(i)=>padL+(H.length===1?iw/2:iw*i/(H.length-1));
 const pts=H.map((h,i)=>[xs(i),padT+ih-ih*Math.min(1,h.completion_rate||0)]);
 s+=`<polyline fill="none" stroke="#38d996" stroke-width="2.5" points="${{pts.map(p=>p.join(",")).join(" ")}}"/>`;
 H.forEach((h,i)=>{{s+=`<circle cx="${{pts[i][0]}}" cy="${{pts[i][1]}}" r="4" fill="#38d996"><title>${{esc(h.label)}}: ${{fmt((h.completion_rate||0)*100,1)}}% · ${{fmt(h.mean_mph,1)}} MPH</title></circle>`;}});
 const mp=H.map((h,i)=>[xs(i),padT+ih-ih*(h.mean_mph||0)/maxMph]);
 s+=`<polyline fill="none" stroke="#5aa9ff" stroke-width="2.5" points="${{mp.map(p=>p.join(",")).join(" ")}}"/>`;
 H.forEach((h,i)=>{{s+=`<circle cx="${{mp[i][0]}}" cy="${{mp[i][1]}}" r="4" fill="#5aa9ff"><title>${{esc(h.label)}}: ${{fmt(h.mean_mph,1)}} MPH</title></circle>`;}});
 const step=Math.max(1,Math.ceil(H.length/7));
 H.forEach((h,i)=>{{if(i%step===0||i===H.length-1){{s+=`<text transform="translate(${{xs(i)}},${{padT+ih+12}}) rotate(-35)" font-size="9.5" fill="#b8c6e6">${{esc((h.label||"").slice(0,18))}}</text>`;}}}});
 s+=`<text x="${{padL-4}}" y="${{padT-3}}" text-anchor="end" font-size="10" fill="#5aa9ff">MPH</text><text x="${{W-padR+4}}" y="${{padT-3}}" font-size="10" fill="#5aa9ff">${{fmt(maxMph,0)}}</text></svg>`;
 let rows='<table class="htable"><thead><tr><th>run</th><th>finished</th><th>completion</th><th>mean MPH</th><th>median MPH</th></tr></thead><tbody>';
 H.slice(-10).reverse().forEach(h=>{{rows+=`<tr><td>${{esc(h.label||"")}}</td><td>${{h.finished}}/${{h.total}}</td><td>${{fmt((h.completion_rate||0)*100,1)}}%</td><td>${{fmt(h.mean_mph,1)}}</td><td>${{fmt(h.median_mph,1)}}</td></tr>`;}});
 rows+='</tbody></table>';
 $("history").innerHTML=s+rows;
}})();

// Tiles
(function(){{
 const R=DATA.results.slice().sort((a,b)=>a.track.localeCompare(b.track));
 $("tiles").innerHTML=R.map(r=>{{
  const cl=r.status==="finished"?"ok":"bad";
  const nm=r.track.replace(/^.*\//,"");
  return `<div class="tile ${{cl}}" title="${{esc(r.track)}}"><div class="tn">${{esc(nm)}}</div><div class="tm">${{r.status==="finished"?fmt(r.truck.avg_mph,1):"—"}} <span style="font-size:11px;color:var(--muted)">MPH</span></div><div class="tf">${{r.status==="finished"?"finished "+fmt(r.truck.race_time,1)+"s":esc(r.failure||r.status)}}</div></div>`;
 }}).join("");
}})();

// Sortable table
document.querySelectorAll("#tracks th").forEach((th,idx)=>{{
 th.addEventListener("click",()=>{{
  const tb=document.querySelector("#tracks tbody"); const rows=[...tb.rows];
  const asc=th.dataset.asc!=="1"; th.dataset.asc=asc?"1":"0";
  rows.sort((a,b)=>{{const x=a.cells[idx].textContent,y=b.cells[idx].textContent; const nx=parseFloat(x),ny=parseFloat(y); const c=(!isNaN(nx)&&!isNaN(ny))?nx-ny:x.localeCompare(y); return asc?c:-c;}});
  rows.forEach(r=>tb.appendChild(r));
 }});
}});
const sims=DATA.results.map(r=>r.sim_ms).sort((a,b)=>a-b);
$("foot").textContent = `Generated ${{new Date().toISOString()}} · ${{DATA.results.length}} track runs · sim time per track median ${{fmt((sims[Math.floor(sims.length/2)]||0)/1000,2)}} s`;
</script></body></html>"##
    );
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(path, html).expect("write report");
}
