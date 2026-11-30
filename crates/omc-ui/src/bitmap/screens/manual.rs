//! The Monster Manual, ported from OpenMTM2 `src/ui/screens/manual.js` and its text, `src/app/manual.js` (carried over
//! as `manual.json`, written out from it): a list of chapters and topics beside the topic shown. Key tables show the
//! player's own keys. The extension modes' list waits for the modes (Phase 7).

use super::Screen;
use crate::bitmap::context::MenuContext;
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, Bar, FrameSpec};
use crate::bitmap::ui::{colors, FontKind, Ui};
use omc_rules::input::bindings::{code_label, merge_bindings};
use serde_json::Value;
use std::sync::OnceLock;

fn manual() -> &'static Value {
    static M: OnceLock<Value> = OnceLock::new();
    M.get_or_init(|| serde_json::from_str(include_str!("manual.json")).unwrap_or(Value::Null))
}

pub struct Manual {
    topic: String,
    scroll: f32,
}

impl Manual {
    pub fn new(topic: Option<&str>) -> Manual {
        let first = manual()[0]["topics"][0]["id"].as_str().unwrap_or("").to_string();
        Manual { topic: topic.map(String::from).unwrap_or(first), scroll: 0.0 }
    }
}

impl Screen for Manual {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "Monster Manual", bar: Bar::None, ..Default::default() });
        if out.back {
            return Nav::Back;
        }
        let r = [16.0, 56.0, 608.0, 336.0];
        ui.panel(r);
        let chapters = manual().as_array().cloned().unwrap_or_default();
        // The contents: the chapters and their topics, a list that scrolls.
        let lh = ui.line_height(FontKind::Body) + 2.0;
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut ids: Vec<Option<String>> = Vec::new();
        let mut found = None;
        for ch in &chapters {
            rows.push(vec![ch["title"].as_str().unwrap_or("").to_uppercase()]);
            ids.push(None);
            for t in ch["topics"].as_array().into_iter().flatten() {
                let id = t["id"].as_str().unwrap_or("");
                if id == self.topic {
                    found = Some(t.clone());
                }
                rows.push(vec![format!("   {}", t["title"].as_str().unwrap_or(""))]);
                ids.push(Some(id.to_string()));
            }
        }
        let at = ids.iter().position(|i| i.as_deref() == Some(self.topic.as_str()));
        let ev = ui.list("manual.contents", [r[0] + 6.0, r[1] + 6.0, 184.0, r[3] - 12.0], &rows, &[], at, true);
        if let Some(Some(id)) = ev.clicked.or(ev.activated).and_then(|k| ids.get(k)) {
            if *id != self.topic {
                self.topic = id.clone();
                self.scroll = 0.0;
            }
        }
        let topic = found.or_else(|| chapters.first().map(|c| c["topics"][0].clone())).unwrap_or(Value::Null);
        // The topic, scrolled by the wheel.
        let art = [r[0] + 196.0, r[1] + 6.0, r[2] - 206.0, r[3] - 12.0];
        let over = ui.input.pointer.map(|p| ui.map.to_stage(p)).is_some_and(|p| crate::bitmap::ui::inside(art, p));
        if over {
            self.scroll = (self.scroll + ui.input.wheel * 20.0).max(0.0);
        }
        let keys = merge_bindings(Some(&ctx.data.settings.bindings));
        let mut y = art[1] - self.scroll;
        let bottom = art[1] + art[3];
        let put = |ui: &mut Ui, text: &str, color: [u8; 4], indent: f32, y: &mut f32| {
            let lines = ui.wrap(FontKind::Body, text, art[2] - indent);
            for l in lines {
                if *y >= art[1] - 1.0 && *y + lh <= bottom {
                    ui.text(FontKind::Body, art[0] + indent, *y, &l, color);
                }
                *y += lh;
            }
        };
        put(ui, topic["title"].as_str().unwrap_or(""), colors::GOLD, 0.0, &mut y);
        y += 4.0;
        for block in topic["body"].as_array().into_iter().flatten() {
            if let Some(s) = block.as_str() {
                put(ui, s, colors::TEXT, 0.0, &mut y);
            } else if let Some(list) = block["list"].as_array() {
                for item in list {
                    put(ui, &format!("- {}", item.as_str().unwrap_or("")), colors::TEXT, 8.0, &mut y);
                }
            } else if block["extensions"].as_bool() == Some(true) {
                put(ui, "The party modes come in a later version.", colors::MUTED, 0.0, &mut y);
            } else {
                let rows: Vec<(String, String)> = if let Some(k) = block["keys"].as_array() {
                    k.iter()
                        .map(|p| {
                            let action = p[0].as_str().unwrap_or("");
                            let shown: Vec<String> = keys.keys(action).iter().map(|c| code_label(c)).collect();
                            (if shown.is_empty() { "-".into() } else { shown.join(", ") }, p[1].as_str().unwrap_or("").to_string())
                        })
                        .collect()
                } else {
                    block["fixed"].as_array().into_iter().flatten().map(|p| (p[0].as_str().unwrap_or("").to_string(), p[1].as_str().unwrap_or("").to_string())).collect()
                };
                for (k, label) in rows {
                    if y >= art[1] - 1.0 && y + lh <= bottom {
                        ui.text_in(FontKind::Body, [art[0] + 4.0, y, 150.0, lh], &k, colors::GOLD, crate::bitmap::ui::Align::Left);
                    }
                    put(ui, &label, colors::TEXT, 160.0, &mut y);
                }
            }
            y += 6.0;
        }
        let total = y + self.scroll - art[1];
        self.scroll = self.scroll.min((total - art[3]).max(0.0));
        Nav::Stay
    }
}
