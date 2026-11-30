//! The error dialog. Ports OpenMTM2 `src/ui/error-dialog.js` (one dialog at a time, later reports queued behind it,
//! the same error counted rather than shown again) and `src/shared/error-report.js` (`explainError`, `formatReport`,
//! the debug rows). MTM2 stops with a message box; this one says what went wrong in plain words and holds the report
//! (what the game knew, the stack) to copy. The app's panic hook feeds it (`openmetalcrush/src/panels.rs`).
//!
//! The browser's own causes (a module that failed to load, the storage quota) have no desktop counterpart; a lost
//! graphics device, a stalled simulation, memory, a file that could not be read and a failed thread do.

use super::widgets::Tr;
use super::{PanelAction, Screen};
use egui::{Context, Id};
use omc_rules::strings::Strings;
use std::collections::{HashMap, VecDeque};

/// What kind of failure, for the plain words (`explainError`'s cases).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The graphics device was lost (`contextLost`).
    DeviceLost,
    /// The simulation stopped answering (`stalled`).
    Stalled,
    /// Anything else; told apart by its message (memory, a file) or its thread.
    Other,
}

/// A failure as reported (`reportError`'s input).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorInput {
    pub message: String,
    /// What the game was doing ("render frame", "simulation step").
    pub where_: String,
    /// The game cannot go on from it.
    pub fatal: bool,
    pub kind: ErrorKind,
    /// The thread it happened on, when not the main one (`error.worker`).
    pub thread: Option<String>,
    /// The first place that names a file and line, which with the message makes two errors the same (`errorKey`).
    pub location: Option<String>,
    pub stack: Vec<String>,
}

/// The plain words: `(title, hint)`, message tags (`explainError`).
pub fn explain(e: &ErrorInput, product: &str) -> (String, String) {
    let text = e.message.to_lowercase();
    if e.kind == ErrorKind::DeviceLost || text.contains("device lost") || text.contains("context lost") {
        return ("The graphics card stopped drawing the game.".into(), "The graphics driver restarted, or it ran out of video memory. Go back to the menu and start the race again; if it happens again, lower Texture size (Options, Display) and Graphics.".into());
    }
    if e.kind == ErrorKind::Stalled {
        return ("The simulation stopped answering.".into(), "The part of the game that moves the trucks has been busy for too long. The race cannot go on; go back to the menu.".into());
    }
    if text.contains("out of memory") || text.contains("allocation failed") || text.contains("capacity overflow") || text.contains("memory allocation") {
        return ("The game ran out of memory.".into(), "Close other programs, lower the draw distance and Graphics in Options, then try again.".into());
    }
    if text.contains("no such file") || text.contains("not found") || text.contains("permission denied") || text.contains("could not be read") {
        return ("A game file could not be read.".into(), "The install may be incomplete or moved. Pick the game folder again from the install screen.".into());
    }
    if e.thread.is_some() {
        return ("A background part of the game failed.".into(), "The game may not work as it should from here. Copy the report, then go back to the menu.".into());
    }
    (format!("Something went wrong in {product}."), "The game may go on, or it may not work as it should. Copy the report so the problem can be fixed.".into())
}

/// One report (`reportError`'s report).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub input: ErrorInput,
    pub title: String,
    pub hint: String,
    pub count: u32,
    pub text: String,
}

/// The report as text, to copy (`formatReport`): the error, what the game knew (`rows`), the stack. `stamp` is the
/// local time as "YYYY-MM-DD HH:MM:SS".
pub fn format_report(e: &ErrorInput, product: &str, stamp: &str, count: u32, rows: &[(String, String)]) -> String {
    let mut lines = vec![format!("{product} error report ({stamp})"), format!("Error: {}", e.message)];
    if !e.where_.is_empty() {
        lines.push(format!("While: {}", e.where_));
    }
    if let Some(t) = &e.thread {
        lines.push(format!("In: {t}"));
    }
    if e.fatal {
        lines.push("Fatal: the game cannot go on from it".into());
    }
    if count > 1 {
        lines.push(format!("Seen: {count} times"));
    }
    let rows: Vec<&(String, String)> = rows.iter().filter(|(_, v)| !v.is_empty()).collect();
    if !rows.is_empty() {
        lines.push(String::new());
        let width = rows.iter().map(|(l, _)| l.chars().count()).max().unwrap_or(0).min(18);
        for (label, value) in rows {
            lines.push(format!("{:<w$}{value}", format!("{label}:"), w = width + 2));
        }
    }
    let stack: Vec<&String> = e.stack.iter().filter(|l| !l.trim().is_empty() && !l.ends_with(&e.message)).take(12).collect();
    if !stack.is_empty() {
        lines.push(String::new());
        lines.push("Stack:".into());
        lines.extend(stack.iter().map(|l| format!("  {}", l.trim())));
    }
    lines.join("\n")
}

/// The dialog and its queue (`startErrorReporting`'s sink and `showNext`).
#[derive(Default)]
pub struct ErrorDialog {
    queue: VecDeque<Report>,
    seen: HashMap<String, u32>,
    copied: bool,
}

impl ErrorDialog {
    pub fn new() -> ErrorDialog {
        ErrorDialog::default()
    }

    /// Whether a report is shown: the race pauses for it.
    pub fn is_open(&self) -> bool {
        !self.queue.is_empty()
    }

    /// Report a failure; `rows` is what the game knew, `stamp` the time. False when the same error was already shown:
    /// it is counted instead.
    pub fn report(&mut self, input: ErrorInput, product: &str, stamp: &str, rows: &[(String, String)]) -> bool {
        let key = format!("{}|{}", input.message, input.location.clone().unwrap_or_default());
        if let Some(n) = self.seen.get_mut(&key) {
            *n += 1;
            let count = *n;
            if let Some(r) = self.queue.iter_mut().find(|r| format!("{}|{}", r.input.message, r.input.location.clone().unwrap_or_default()) == key) {
                r.count = count;
            }
            return false;
        }
        self.seen.insert(key, 1);
        let (title, hint) = explain(&input, product);
        let text = format_report(&input, product, stamp, 1, rows);
        self.queue.push_back(Report { input, title, hint, count: 1, text });
        true
    }

    /// Forget what was shown, so the same error is shown again (a new race; `resetReports`).
    pub fn reset(&mut self) {
        self.seen.clear();
    }

    /// Draw the report at the front of the queue. Main menu empties the queue and goes to the start screen; Restart
    /// starts the app again (the page's Reload); Continue, for an error the game can go on from, shows the next.
    pub fn show(&mut self, ctx: &Context, strings: &Strings, product: &str) -> Vec<PanelAction> {
        let mut out = Vec::new();
        let Some(report) = self.queue.front() else { return out };
        let t = Tr(strings);
        let mut leave: Option<u8> = None;
        let mut text = report.text.clone();
        let fatal = report.input.fatal;
        egui::Modal::new(Id::unique("omc-error-dialog")).show(ctx, |ui| {
            ui.set_max_width(560.0);
            ui.heading(t.a("<<1>> error", &[product]));
            ui.strong(t.s(&report.title));
            ui.label(t.s(&report.hint));
            if report.count > 1 {
                ui.label(t.a("This error happened <<1>> times.", &[&report.count.to_string()]));
            }
            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut text).code_editor().desired_rows(12).desired_width(f32::INFINITY).interactive(true));
            });
            ui.horizontal(|ui| {
                if self.copied {
                    ui.weak(t.s("Copied"));
                }
                if ui.button(t.s("Copy report")).clicked() {
                    ctx.copy_text(report.text.clone());
                    self.copied = true;
                }
                if ui.button(t.s("Main menu")).clicked() {
                    leave = Some(0);
                }
                if ui.button(t.s("Restart")).clicked() {
                    leave = Some(1);
                }
                // A fatal error has nothing to go back to.
                if !fatal && ui.button(t.s("Continue")).clicked() {
                    leave = Some(2);
                }
            });
        });
        match leave {
            Some(0) => {
                self.queue.clear();
                out.push(PanelAction::Go(Screen::Start));
            }
            Some(1) => {
                self.queue.clear();
                out.push(PanelAction::Restart);
            }
            Some(_) => {
                self.queue.pop_front();
            }
            None => {}
        }
        if leave.is_some() {
            self.copied = false;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(message: &str) -> ErrorInput {
        ErrorInput { message: message.into(), where_: "render frame".into(), fatal: false, kind: ErrorKind::Other, thread: None, location: Some("src/app.rs:10:5".into()), stack: vec!["at app::frame".into()] }
    }

    #[test]
    fn the_same_error_is_counted_and_the_report_reads_as_openmtm2s() {
        let mut d = ErrorDialog::new();
        let rows = vec![("Version".to_string(), "OMC v0.7.5".to_string()), ("Screen".to_string(), String::new())];
        assert!(d.report(input("index out of bounds"), "OMC", "2026-11-27 10:00:00", &rows));
        assert!(!d.report(input("index out of bounds"), "OMC", "2026-11-27 10:00:01", &rows));
        assert_eq!(d.queue[0].count, 2);
        let text = &d.queue[0].text;
        assert!(text.starts_with("OMC error report (2026-11-27 10:00:00)\nError: index out of bounds\nWhile: render frame\n\nVersion: OMC v0.7.5\n\nStack:\n  at app::frame"), "{text}");
        assert_eq!(d.queue[0].title, "Something went wrong in OMC.");
        let mut bg = input("boom");
        bg.thread = Some("sim".into());
        assert_eq!(explain(&bg, "OMC").0, "A background part of the game failed.");
        assert_eq!(explain(&input("memory allocation of 8 bytes failed"), "OMC").0, "The game ran out of memory.");
        let ctx = Context::default();
        crate::panels::test_pass(&ctx, |ctx| {
            assert!(d.show(ctx, &Strings::default(), "OMC").is_empty());
        });
        assert!(d.is_open());
    }
}
