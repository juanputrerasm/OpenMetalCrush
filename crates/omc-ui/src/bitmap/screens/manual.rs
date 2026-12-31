//! The Monster Manual, ported from OpenMTM2 `src/ui/screens/manual.js` and its text, `src/app/manual.js` (carried over
//! as `manual.json`, written out from it): a list of chapters and topics beside the topic shown. Key tables show the
//! player's own keys.
//!
//! The text names the product as `{product}`, filled from `product.rs` (OpenMTM2's text says OpenMTM2), and its
//! browser wording is the desktop app's (the browser's storage, sound and gamepad notes). The topic scrolls only when
//! it is taller than its box.
//!
//! Departures (OMC only, user 2026-12-03): OpenMTM2 lists the extension modes' names and descriptions on one page
//! (`{ extensions: true }`); here the chapter "Extra game modes" gives each mode a page of its own, written from the
//! ported rules (`omc_rules::extensions`), and a page naming an `extension` shows only while that mode is ported.
//! The Crash damage page covers Wheels damage and Combat's damage. Back is at the bottom right (`Bar::Back`), not at
//! the top.

use super::Screen;
use crate::bitmap::context::MenuContext;
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, Bar, BarAction, FrameSpec};
use crate::bitmap::ui::{colors, FontKind, Ui};
use omc_rules::input::bindings::{code_label, merge_bindings};
use serde_json::Value;
use std::sync::OnceLock;

fn manual() -> &'static Value {
    static M: OnceLock<Value> = OnceLock::new();
    M.get_or_init(|| serde_json::from_str(include_str!("manual.json")).unwrap_or(Value::Null))
}

/// Whether a topic is in the contents: a mode's page only while the mode is offered (ported).
fn shown(topic: &Value) -> bool {
    topic["extension"].as_str().is_none_or(omc_rules::extensions::is_ported)
}

pub struct Manual {
    topic: String,
    scroll: f32,
    /// How far the topic shown can scroll, measured as it was last drawn (0 until then, and when it fits).
    max_scroll: f32,
    /// Opened on a topic: the contents scroll to its chapter on the first frame.
    reveal: bool,
}

impl Manual {
    pub fn new(topic: Option<&str>) -> Manual {
        let first = manual()[0]["topics"][0]["id"].as_str().unwrap_or("").to_string();
        Manual { reveal: topic.is_some(), topic: topic.map(String::from).unwrap_or(first), scroll: 0.0, max_scroll: 0.0 }
    }
}

impl Screen for Manual {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "Monster Manual", bar: Bar::Back, ..Default::default() });
        if out.back || out.action == Some(BarAction::Back) {
            return Nav::Back;
        }
        let r = [16.0, 56.0, 608.0, 336.0];
        ui.panel(r);
        let chapters = manual().as_array().cloned().unwrap_or_default();
        let product = ctx.product.0;
        // `t(...)` on every title, paragraph and label (manual.js); a text naming `{product}` is OpenMTM2's own with
        // OpenMTM2 in its place, so its table entry is looked up under that.
        let strings = ctx.strings;
        let named = |s: &str| match strings.get(s) {
            Some(x) => x.replace("{product}", product),
            None => match strings.get(&s.replace("{product}", "OpenMTM2")).filter(|_| s.contains("{product}")) {
                Some(x) => x.replace("OpenMTM2", product),
                None => s.replace("{product}", product),
            },
        };
        // The contents: the chapters and their topics, a list that scrolls.
        let lh = ui.line_height(FontKind::Body) + 2.0;
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut ids: Vec<Option<String>> = Vec::new();
        let mut found = None;
        for ch in &chapters {
            rows.push(vec![named(ch["title"].as_str().unwrap_or("")).to_uppercase()]);
            ids.push(None);
            for t in ch["topics"].as_array().into_iter().flatten().filter(|t| shown(t)) {
                let id = t["id"].as_str().unwrap_or("");
                if id == self.topic {
                    found = Some(t.clone());
                }
                rows.push(vec![format!("   {}", named(t["title"].as_str().unwrap_or("")))]);
                ids.push(Some(id.to_string()));
            }
        }
        let at = ids.iter().position(|i| i.as_deref() == Some(self.topic.as_str()));
        if std::mem::take(&mut self.reveal) {
            if let Some(at) = at {
                // The chapter's heading on top: the last row without a topic at or before it.
                let heading = ids[..=at].iter().rposition(Option::is_none).unwrap_or(0);
                ui.scroll_list_to("manual.contents", heading);
            }
        }
        let ev = ui.list("manual.contents", [r[0] + 6.0, r[1] + 6.0, 184.0, r[3] - 12.0], &rows, &[], at, true);
        if let Some(Some(id)) = ev.clicked.or(ev.activated).and_then(|k| ids.get(k)) {
            if *id != self.topic {
                self.topic = id.clone();
                self.scroll = 0.0;
                self.max_scroll = 0.0;
            }
        }
        let topic = found.or_else(|| chapters.first().map(|c| c["topics"][0].clone())).unwrap_or(Value::Null);
        // The topic, scrolled by the wheel as far as its text runs past the box, measured when it was last drawn.
        let art = [r[0] + 196.0, r[1] + 6.0, r[2] - 206.0, r[3] - 12.0];
        let over = ui.input.pointer.map(|p| ui.map.to_stage(p)).is_some_and(|p| crate::bitmap::ui::inside(art, p)) && !ui.shut();
        if over {
            self.scroll = (self.scroll + ui.input.wheel * 20.0).clamp(0.0, self.max_scroll);
        }
        self.scroll = self.scroll.min(self.max_scroll);
        let keys = merge_bindings(Some(&ctx.data.settings.bindings));
        let mut y = art[1] - self.scroll;
        let bottom = art[1] + art[3];
        let put = |ui: &mut Ui, text: &str, color: [u8; 4], indent: f32, y: &mut f32| {
            let lines = ui.wrap(FontKind::Body, &named(text), art[2] - indent);
            for l in lines {
                if *y >= art[1] - 1.0 && *y + lh <= bottom {
                    ui.text(FontKind::Body, art[0] + indent, *y, &l, color);
                }
                *y += lh;
            }
        };
        put(ui, topic["title"].as_str().unwrap_or(""), colors::GOLD, 0.0, &mut y);
        y += 4.0;
        let mut end = y;
        for block in topic["body"].as_array().into_iter().flatten() {
            if let Some(s) = block.as_str() {
                put(ui, s, colors::TEXT, 0.0, &mut y);
            } else if let Some(list) = block["list"].as_array() {
                for item in list {
                    put(ui, &format!("- {}", named(item.as_str().unwrap_or(""))), colors::TEXT, 8.0, &mut y);
                }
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
            end = y;
            y += 6.0;
        }
        // The text's height without the gap after its last block: a topic that fits never scrolls.
        let total = end + self.scroll - art[1];
        self.max_scroll = (total - art[3]).max(0.0);
        self.scroll = self.scroll.min(self.max_scroll);
        Nav::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_offered_mode_has_its_page() {
        let chapters = manual().as_array().expect("manual.json parses");
        let modes = chapters.iter().find(|c| c["title"] == "Extra game modes").expect("the extra modes' chapter");
        let pages: Vec<&str> = modes["topics"].as_array().unwrap().iter().filter_map(|t| t["extension"].as_str()).collect();
        for e in omc_rules::extensions::EXTENSIONS.iter().filter(|e| omc_rules::extensions::is_ported(e.id)) {
            assert!(pages.contains(&e.id), "{} has no manual page", e.id);
        }
        let text = include_str!("manual.json");
        assert!(!text.contains('\u{2014}') && !text.to_lowercase().contains("browser") && !text.contains("later version"));
    }
}
