//! Ports `src/evo/script.ts`: 4x4 Evolution 2's track scripts, `SCRIPTS\<track>.SC` (4x42.exe ..\core\event.cpp,
//! the command reader 0x450170). A line is one rule: conditions (`&&` or `&`, each a call or a flag, perhaps
//! negated with `!`), `->`, then actions (calls separated by `;`). `//` starts a comment.

use super::text::split_evo_lines;
use crate::text::js_trim;
use serde::Serialize;

/// A call: `name(args)`. `EvoScriptCall`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EvoScriptCall {
    pub name: String,
    pub args: Vec<String>,
}

/// One condition. `EvoScriptCondition`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EvoScriptCondition {
    pub negate: bool,
    /// A call, or `None` for a flag.
    pub call: Option<EvoScriptCall>,
    pub flag: Option<String>,
}

/// One rule. `EvoScriptRule`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EvoScriptRule {
    /// Empty for a rule with no `->`.
    pub conditions: Vec<EvoScriptCondition>,
    pub actions: Vec<EvoScriptCall>,
    /// The line it was read from, counted from 1.
    pub line: usize,
}

/// A parsed script. `EvoScript`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvoScript {
    pub source_name: String,
    pub rules: Vec<EvoScriptRule>,
    pub warnings: Vec<String>,
}

/// Splits `text` on any of `separators` (tried in order) where it is outside quotes and brackets; parts trimmed,
/// empty ones dropped. `splitOutside`.
fn split_outside(text: &[char], separators: &[&str]) -> Vec<String> {
    let mut parts = Vec::new();
    let (mut depth, mut quoted, mut start) = (0i64, false, 0usize);
    let mut i = 0;
    while i < text.len() {
        let ch = text[i];
        if ch == '"' {
            quoted = !quoted;
        } else if !quoted && ch == '(' {
            depth += 1;
        } else if !quoted && ch == ')' {
            depth -= 1;
        } else if !quoted && depth == 0 {
            let hit = separators.iter().find(|s| {
                let s: Vec<char> = s.chars().collect();
                text.len() >= i + s.len() && text[i..i + s.len()] == s[..]
            });
            if let Some(s) = hit {
                parts.push(text[start..i].iter().collect::<String>());
                i += s.chars().count() - 1;
                start = i + 1;
            }
        }
        i += 1;
    }
    parts.push(text[start.min(text.len())..].iter().collect::<String>());
    parts.iter().map(|p| js_trim(p).to_string()).filter(|p| !p.is_empty()).collect()
}

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(f) if f.is_ascii_alphabetic() || f == '_') && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
}

/// `/^([A-Za-z_][A-Za-z0-9_]*)\s*\((.*)\)\s*$/s`.
fn parse_call(text: &str) -> Option<EvoScriptCall> {
    let t = js_trim(text);
    let n = t.bytes().take_while(|c| c.is_ascii_alphanumeric() || *c == b'_').count();
    if n == 0 || t.as_bytes()[0].is_ascii_digit() {
        return None;
    }
    let name = &t[..n];
    let rest = t[n..].trim_start_matches(crate::text::is_js_whitespace);
    let rest = rest.strip_prefix('(')?;
    let rest = rest.trim_end_matches(crate::text::is_js_whitespace);
    let inner = rest.strip_suffix(')')?;
    let args = if js_trim(inner).is_empty() {
        Vec::new()
    } else {
        split_outside(&inner.chars().collect::<Vec<_>>(), &[","])
            .into_iter()
            .map(|a| if a.len() >= 2 && a.starts_with('"') && a.ends_with('"') { a[1..a.len() - 1].to_string() } else { a })
            .collect()
    };
    Some(EvoScriptCall { name: name.to_string(), args })
}

/// A line with its `//` comment, outside quotes, removed. `stripComment`.
fn strip_comment(line: &str) -> String {
    let c: Vec<char> = line.chars().collect();
    let mut quoted = false;
    for i in 0..c.len().saturating_sub(1) {
        if c[i] == '"' {
            quoted = !quoted;
        } else if !quoted && c[i] == '/' && c[i + 1] == '/' {
            return c[..i].iter().collect();
        }
    }
    line.to_string()
}

/// Parse a track script. `parseEvoScript`.
pub fn parse_evo_script(bytes: &[u8], source_name: &str) -> EvoScript {
    let mut rules = Vec::new();
    let mut warnings = Vec::new();
    for (index, raw) in split_evo_lines(bytes).iter().enumerate() {
        let stripped = strip_comment(raw);
        let text = js_trim(&stripped);
        if text.is_empty() {
            continue;
        }
        let (left, right) = match text.find("->") {
            Some(a) => (&text[..a], &text[a + 2..]),
            None => ("", text),
        };
        let mut conditions = Vec::new();
        for part in split_outside(&left.chars().collect::<Vec<_>>(), &["&&", "&"]) {
            let negate = part.starts_with('!');
            let body = if negate { js_trim(&part[1..]).to_string() } else { part.clone() };
            if let Some(call) = parse_call(&body) {
                conditions.push(EvoScriptCondition { negate, call: Some(call), flag: None });
            } else if is_ident(&body) {
                conditions.push(EvoScriptCondition { negate, call: None, flag: Some(body) });
            } else {
                warnings.push(format!("{source_name}:{}: unreadable condition \"{part}\"", index + 1));
            }
        }
        let mut actions = Vec::new();
        for part in split_outside(&right.chars().collect::<Vec<_>>(), &[";"]) {
            match parse_call(&part) {
                Some(call) => actions.push(call),
                None => warnings.push(format!("{source_name}:{}: unreadable action \"{part}\"", index + 1)),
            }
        }
        if !actions.is_empty() {
            rules.push(EvoScriptRule { conditions, actions, line: index + 1 });
        }
    }
    EvoScript { source_name: source_name.into(), rules, warnings }
}
