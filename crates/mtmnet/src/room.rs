//! The online room protocol, version 1 (OpenMTM2 Server docs/PROTOCOL.md): what a client and the room server
//! (openmtm2d) say to each other over one WebSocket. Ports OpenMTM2 `src/net/vendor/mtmnet/room-messages.js`,
//! generated from OpenMTM2 Server 0.4.4 `protocol/room-messages.js` (the same code; only the vendored copy's first
//! line, the generated-from note, differs).
//!
//! - Text frames hold one JSON object each, with a `type`. A request may carry an `id`; its answer is
//!   `{ type: "result", id, ... }` or `{ type: "error", id, code, message }`.
//! - Binary frames hold truck state ([`encode_state`] / [`decode_state`]), 68 bytes, little-endian, or, in a relay
//!   room, an opaque relay frame ([`encode_relay`] / [`decode_relay`]) whose first byte is [`RELAY_TAG`].
//!
//! [`check_client`] validates a client's message (parsed JSON) against the tables below and gives it back with
//! unknown fields dropped, or the refusal. The server uses it on every frame; a client may use it to test itself.
//!
//! Departures, where Rust's types cannot hold what JavaScript can: a string cut inside a surrogate pair (a rule's
//! value at 64 UTF-16 units, an unknown type's name at 20) loses the half pair instead of keeping a lone surrogate;
//! with several bad rules, the one named is the first in key order (serde_json's map), not in the client's order.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;

/// The room protocol's version (`ROOM_PROTOCOL`), `hello.protocol`.
pub const ROOM_PROTOCOL: u32 = 1;
/// The WebSocket path on a room server (`ROOM_PATH`).
pub const ROOM_PATH: &str = "/play";

/// Sizes the server enforces (`LIMITS`). Text lengths are in UTF-16 units, as the JavaScript counts them.
pub mod limits {
    pub const PLAYER_NAME: usize = 24;
    pub const ROOM_NAME: usize = 40;
    pub const PASSWORD: usize = 32;
    pub const CHAT: usize = 160;
    pub const TRUCK: usize = 40;
    pub const SIT: usize = 20;
    pub const TRACK_NAME: usize = 80;
    pub const MODE: usize = 32;
    pub const MAX_PLAYERS: usize = 16;
    pub const COMPUTERS: usize = 15;
    pub const LAPS: usize = 99;
    pub const TEXT_FRAME: usize = 8192;
    pub const CODE: usize = 6;
    pub const RULES: usize = 2048;
}

/// Error codes in `{ type: "error", code }` (`ERROR`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    BadRequest,
    Protocol,
    HelloFirst,
    NotFound,
    Full,
    Password,
    NotOwner,
    State,
    NotInRoom,
    Rate,
    Limit,
    Shutdown,
    Capability,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 13] = [
        ErrorCode::BadRequest,
        ErrorCode::Protocol,
        ErrorCode::HelloFirst,
        ErrorCode::NotFound,
        ErrorCode::Full,
        ErrorCode::Password,
        ErrorCode::NotOwner,
        ErrorCode::State,
        ErrorCode::NotInRoom,
        ErrorCode::Rate,
        ErrorCode::Limit,
        ErrorCode::Shutdown,
        ErrorCode::Capability,
    ];

    /// The code as it travels.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::BadRequest => "bad-request",
            ErrorCode::Protocol => "protocol",
            ErrorCode::HelloFirst => "hello-first",
            ErrorCode::NotFound => "not-found",
            ErrorCode::Full => "full",
            ErrorCode::Password => "password",
            ErrorCode::NotOwner => "not-owner",
            ErrorCode::State => "state",
            ErrorCode::NotInRoom => "not-in-room",
            ErrorCode::Rate => "rate-limited",
            ErrorCode::Limit => "limit",
            ErrorCode::Shutdown => "shutting-down",
            ErrorCode::Capability => "capability",
        }
    }

    /// A code from its text, `None` for one this version does not know.
    pub fn parse(s: &str) -> Option<ErrorCode> {
        ErrorCode::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Capabilities a client may declare in `hello.caps`, and the server in its `features` (`CAPS`).
pub mod caps {
    /// The opaque relay channel (PROTOCOL.md "Relay rooms"), for Community Patch 3 and 4's own game packets.
    pub const CP3_RELAY: &str = "cp3-relay/1";
    /// The room protocol's own races (state frames, the server's barriers and results, extension modes), declared by
    /// OpenMTM2. A client that declares the relay without it (Community Patch 4) races only in relay rooms.
    pub const ROOM_RACE: &str = "room-race/1";
}

/// Whether a client races only over the relay (`relayOnly`): it declared `cp3-relay/1` and not `room-race/1`.
pub fn relay_only<S: AsRef<str>>(caps: &[S]) -> bool {
    let has = |c: &str| caps.iter().any(|x| x.as_ref() == c);
    has(caps::CP3_RELAY) && !has(caps::ROOM_RACE)
}
/// How many capabilities `hello.caps` may hold (`CAPS_MAX`).
pub const CAPS_MAX: usize = 16;
/// How long each capability may be (`CAP_LENGTH`).
pub const CAP_LENGTH: usize = 32;

/// WebSocket close codes the server uses besides 1000 and 1001 (`CLOSE`).
pub mod close {
    pub const PROTOCOL: u16 = 4000;
    pub const BANNED: u16 = 4003;
    pub const KICKED: u16 = 4004;
    pub const RATE: u16 = 4008;
    pub const TOO_MANY: u16 = 4009;
    pub const IDLE: u16 = 4010;
}

/// Room states (`ROOM_STATE`).
pub mod room_state {
    pub const LOBBY: &str = "lobby";
    pub const LOADING: &str = "loading";
    pub const RACING: &str = "racing";
}

/// Race events a client may send in `{ type: "race", e }`, relayed as `{ type: "race", from, e }` (`RACE_EVENTS`).
pub const RACE_EVENTS: [&str; 11] = ["positions", "go", "split", "damage", "lights", "horn", "yeehaw", "gone", "mode", "modeTruck", "wheels"];

/// Room codes: six characters from an alphabet without look-alikes (`CODE_ALPHABET`).
pub const CODE_ALPHABET: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// A new room code (`roomCode`), `random` giving numbers in [0, 1) as `Math.random` does.
pub fn room_code(mut random: impl FnMut() -> f64) -> String {
    let alphabet = CODE_ALPHABET.as_bytes();
    (0..limits::CODE)
        .map(|_| {
            let i = (random() * alphabet.len() as f64).floor() as usize;
            char::from(alphabet[i.min(alphabet.len() - 1)])
        })
        .collect()
}

/// Whether text is a room code (`isRoomCode`).
pub fn is_room_code(s: &str) -> bool {
    s.chars().count() == limits::CODE && s.chars().all(|c| CODE_ALPHABET.contains(c))
}

// ---- Validation ----

/// A field's spec (the JavaScript's `[type, ...args, "?"]`); `opt` makes it optional (missing or null).
#[derive(Debug)]
enum Spec {
    /// Text, NFC-normalised, control characters dropped, trimmed, then `min` to `max` UTF-16 units.
    Str { min: usize, max: usize, opt: bool },
    /// A whole number from `min` to `max`.
    Int { min: i64, max: i64, opt: bool },
    /// A finite number from `min` to `max`.
    Num { min: f64, max: f64, opt: bool },
    Bool { opt: bool },
    /// An object of these fields, the others dropped.
    Obj { fields: &'static [(&'static str, Spec)], opt: bool },
    /// A list of at most `max`.
    List { item: &'static Spec, max: usize, opt: bool },
    /// Anything, kept whole.
    Any { opt: bool },
    /// Any JSON object, kept whole (its size is bounded by the frame's).
    FreeObj { opt: bool },
    /// A flat object of rules: names of letters, digits, dots, underscores and hyphens, values text, number or
    /// boolean only, `limits::RULES` characters as JSON at most.
    Rules { opt: bool },
    /// A capability name: 1 to 32 of a to z, 0 to 9, dot, slash, hyphen.
    Cap,
}

const fn str_(min: usize, max: usize) -> Spec {
    Spec::Str { min, max, opt: false }
}
const fn str_opt(min: usize, max: usize) -> Spec {
    Spec::Str { min, max, opt: true }
}
const fn int(min: i64, max: i64) -> Spec {
    Spec::Int { min, max, opt: false }
}
const fn int_opt(min: i64, max: i64) -> Spec {
    Spec::Int { min, max, opt: true }
}
const fn num(min: f64, max: f64) -> Spec {
    Spec::Num { min, max, opt: false }
}
const BOOL_OPT: Spec = Spec::Bool { opt: true };

const U32_MAX: i64 = 0xffff_ffff;
const MEMBER: Spec = int(1, 0x7fff_ffff);
const VEHICLE: Spec = int(1, limits::MAX_PLAYERS as i64);

/// The fields of every message a client may send, by type (`CLIENT_MESSAGES`).
static CLIENT_MESSAGES: &[(&str, &[(&str, Spec)])] = &[
    ("hello", &[
        ("protocol", int(1, 0xffff)),
        ("name", str_(1, limits::PLAYER_NAME)),
        ("client", str_opt(0, 40)),
        ("caps", Spec::List { item: &Spec::Cap, max: CAPS_MAX, opt: true }),
    ]),
    ("list", &[]),
    // `relay`: a relay room (PROTOCOL.md "Relay rooms"); by default when the creator declared caps::CP3_RELAY.
    ("create", &[
        ("name", str_(1, limits::ROOM_NAME)),
        ("password", str_opt(0, limits::PASSWORD)),
        ("maxPlayers", int_opt(2, limits::MAX_PLAYERS as i64)),
        ("public", BOOL_OPT),
        ("classic", BOOL_OPT),
        ("relay", BOOL_OPT),
    ]),
    ("join", &[("room", str_(1, 16)), ("password", str_opt(0, limits::PASSWORD))]),
    ("leave", &[]),
    ("profile", &[
        ("truck", str_opt(0, limits::TRUCK)),
        ("skill", int_opt(0, 2)),
        ("location", int_opt(0, 99)),
        ("ready", BOOL_OPT),
        ("team", int_opt(0, 15)),
        ("latency", int_opt(0, 60000)),
        ("content", Spec::Obj { fields: &[("sit", str_(1, limits::SIT)), ("crc", int(-1, U32_MAX))], opt: true }),
        // The checksum of the POD that holds `truck`, as the track's (CRC-32/MPEG-2 over the whole archive); -1 unknown.
        ("truckCrc", int_opt(-1, U32_MAX)),
    ]),
    // `to` one member (private); `team` the sender's teammates, as its race decides them (`to` wins over it).
    ("chat", &[
        ("text", str_(1, limits::CHAT)),
        ("to", Spec::Int { min: 1, max: 0x7fff_ffff, opt: true }),
        ("team", Spec::List { item: &MEMBER, max: limits::MAX_PLAYERS, opt: true }),
    ]),
    ("settings", &[
        ("track", Spec::Obj {
            fields: &[("sit", str_(1, limits::SIT)), ("name", str_opt(0, limits::TRACK_NAME)), ("crc", int(-1, U32_MAX))],
            opt: true,
        }),
        ("laps", int_opt(1, limits::LAPS as i64)),
        ("weather", int_opt(-1, 15)),
        ("mode", str_opt(0, limits::MODE)),
        ("computers", int_opt(0, limits::COMPUTERS as i64)),
        ("damage", BOOL_OPT),
        ("collisions", BOOL_OPT),
        // OpenMTM2's Wheels damage: on or off, and the seconds before the wheels go back on (0 never).
        ("wheels", BOOL_OPT),
        ("wheelsRepairS", int_opt(0, 600)),
        // OpenMTM2's host rules (0.4.0): one flat object the server keeps whole and hands to every member.
        ("rules", Spec::Rules { opt: true }),
    ]),
    ("kick", &[("member", MEMBER)]),
    ("start", &[
        ("weather", int(0, 15)),
        ("computers", Spec::List {
            item: &Spec::Obj {
                fields: &[("name", str_(1, limits::PLAYER_NAME)), ("truck", str_(0, limits::TRUCK)), ("truckCrc", int_opt(-1, U32_MAX))],
                opt: false,
            },
            max: limits::COMPUTERS,
            opt: true,
        }),
    ]),
    ("loaded", &[]),
    // A relay room's owner ends its race: the room is back in the lobby (relay rooms run their own results).
    ("finish", &[]),
    ("race", &[("e", Spec::Any { opt: false })]),
    ("result", &[("laps", int(0, 10000)), ("total", num(0.0, 1e7)), ("best", num(-1e7, 1e7)), ("lapsLed", int_opt(0, 10000))]),
    ("ping", &[("t", num(-1e15, 1e15))]),
];

/// The fields of every race event, by kind (`RACE_EVENT_FIELDS`).
static RACE_EVENT_FIELDS: &[(&str, &[(&str, Spec)])] = &[
    ("positions", &[(
        "positions",
        Spec::List { item: &Spec::List { item: &num(-1e7, 1e7), max: 3, opt: true }, max: limits::MAX_PLAYERS + 1, opt: false },
    )]),
    ("go", &[]),
    ("split", &[("vehicle", VEHICLE), ("next", int(0, 1000)), ("split", num(0.0, 1e6))]),
    // `parts` and `hanging`: a destructible truck's (MTM2.2's .TR2) parts that are off, and that hang, as bit masks.
    ("damage", &[("vehicle", VEHICLE), ("code", int(0, U32_MAX)), ("parts", int_opt(0, 0xffff)), ("hanging", int_opt(0, 0xffff))]),
    ("lights", &[("vehicle", VEHICLE), ("lamps", int(0, U32_MAX))]),
    ("horn", &[("vehicle", VEHICLE)]),
    ("yeehaw", &[("vehicle", VEHICLE)]),
    ("gone", &[("vehicle", VEHICLE)]),
    // An extension mode's state, from the room owner (PROTOCOL.md "Extension modes"); its shape is the mode's.
    ("mode", &[("data", Spec::FreeObj { opt: false })]),
    // An extension mode's state for the trucks one client drives, sent as that player's vehicle (Combat).
    ("modeTruck", &[("vehicle", VEHICLE), ("data", Spec::FreeObj { opt: false })]),
    // OpenMTM2's Wheels damage: `lost` and `axles` bit masks, `wear` what is left of each wheel, `repairs`, `pits`.
    ("wheels", &[
        ("vehicle", VEHICLE),
        ("lost", int(0, 15)),
        ("axles", int(0, 3)),
        ("wear", Spec::List { item: &num(0.0, 1.0), max: 4, opt: true }),
        ("repairs", int_opt(0, 1_000_000)),
        ("pits", int_opt(0, 1_000_000)),
    ]),
];

fn fields_of(table: &'static [(&'static str, &'static [(&'static str, Spec)])], key: &str) -> Option<&'static [(&'static str, Spec)]> {
    table.iter().find(|(k, _)| *k == key).map(|(_, f)| *f)
}

/// A number's text as JavaScript's `String(number)` writes it (ECMAScript Number::toString): shortest digits, plain
/// from 1e-6 up to 1e21, else `1.5e+21`.
pub(crate) fn js_number(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x < 0.0 {
        return format!("-{}", js_number(-x));
    }
    if x.is_infinite() {
        return "Infinity".into();
    }
    // Rust's `{:e}` gives the shortest digits that read back the same: "1.2345e3".
    let e = format!("{x:e}");
    let (mantissa, exp) = e.split_once('e').expect("exponent form");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exp.parse::<i32>().expect("exponent") + 1;
    if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let sign = if n > 0 { '+' } else { '-' };
        let rest = if k > 1 { format!(".{}", &digits[1..]) } else { String::new() };
        format!("{}{rest}e{sign}{}", &digits[..1], (n - 1).abs())
    }
}

/// A value as JavaScript's `String(value)` writes it.
fn js_string(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => js_number(n.as_f64().unwrap_or(f64::NAN)),
        Some(Value::String(s)) => s.clone(),
        // An array joins its items, null ones as empty text.
        Some(Value::Array(a)) => a.iter().map(|x| if x.is_null() { String::new() } else { js_string(Some(x)) }).collect::<Vec<_>>().join(","),
        Some(Value::Object(_)) => "[object Object]".into(),
    }
}

/// The first `n` UTF-16 units of text (`slice(0, n)`); a pair cut in half loses the half.
fn utf16_prefix(s: &str, n: usize) -> String {
    let mut used = 0;
    s.chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= n
        })
        .collect()
}

/// How many UTF-16 units text is long (JavaScript's `length`).
fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Whitespace as ECMAScript's `trim` takes it (WhiteSpace and LineTerminator).
fn js_space(c: char) -> bool {
    matches!(c, '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// How long a value is as `JSON.stringify` writes it, in UTF-16 units (text, numbers and booleans, as rules hold).
fn json_len(v: &Value) -> usize {
    match v {
        Value::String(s) => json_text_len(s),
        Value::Number(n) => js_number(n.as_f64().unwrap_or(0.0)).len(),
        Value::Bool(true) => 4,
        Value::Bool(false) => 5,
        Value::Null => 4,
        Value::Array(a) => 2 + a.iter().map(json_len).sum::<usize>() + a.len().saturating_sub(1),
        Value::Object(o) => 2 + o.iter().map(|(k, x)| json_text_len(k) + 1 + json_len(x)).sum::<usize>() + o.len().saturating_sub(1),
    }
}

fn json_text_len(s: &str) -> usize {
    2 + s
        .chars()
        .map(|c| match c {
            '"' | '\\' | '\u{8}' | '\u{c}' | '\n' | '\r' | '\t' => 2,
            c if (c as u32) < 0x20 => 6,
            c => c.len_utf16(),
        })
        .sum::<usize>()
}

/// A whole number as `Number.isInteger` takes one.
fn as_integer(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite() && x.fract() == 0.0)
}

fn is_rule_name(k: &str) -> bool {
    (1..=48).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

fn is_cap(s: &str) -> bool {
    (1..=CAP_LENGTH).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'/' | b'-'))
}

/// One value against its spec (`checkValue`): `Ok(None)` for an optional value left out, else the value as kept.
fn check_value(spec: &Spec, v: Option<&Value>, path: &str) -> Result<Option<Value>, String> {
    let opt = match spec {
        Spec::Str { opt, .. }
        | Spec::Int { opt, .. }
        | Spec::Num { opt, .. }
        | Spec::Bool { opt }
        | Spec::Obj { opt, .. }
        | Spec::List { opt, .. }
        | Spec::Any { opt }
        | Spec::FreeObj { opt }
        | Spec::Rules { opt } => *opt,
        Spec::Cap => false,
    };
    let v = match v {
        None | Some(Value::Null) if opt => return Ok(None),
        None | Some(Value::Null) => return Err(format!("{path} is missing")),
        Some(v) => v,
    };
    let object = |v: &Value| v.as_object().cloned().ok_or_else(|| format!("{path} must be an object"));
    Ok(Some(match spec {
        Spec::Str { min, max, .. } => {
            let s = v.as_str().ok_or_else(|| format!("{path} must be text"))?;
            let t: String = s.nfc().filter(|&c| !(c <= '\u{1f}' || c == '\u{7f}')).collect();
            let t = t.trim_matches(js_space);
            let n = utf16_len(t);
            if n < *min || n > *max {
                return Err(format!("{path} must be {min} to {max} characters"));
            }
            Value::String(t.to_owned())
        }
        Spec::Int { min, max, .. } => {
            match as_integer(v) {
                Some(x) if x >= *min as f64 && x <= *max as f64 => {}
                _ => return Err(format!("{path} must be a whole number from {min} to {max}")),
            }
            v.clone()
        }
        Spec::Num { min, max, .. } => {
            match v.as_f64() {
                Some(x) if x.is_finite() && x >= *min && x <= *max => {}
                _ => return Err(format!("{path} must be a number")),
            }
            v.clone()
        }
        Spec::Bool { .. } => {
            if !v.is_boolean() {
                return Err(format!("{path} must be true or false"));
            }
            v.clone()
        }
        Spec::Obj { fields, .. } => {
            let o = v.as_object().ok_or_else(|| format!("{path} must be an object"))?;
            Value::Object(check_fields(fields, o, path)?)
        }
        Spec::List { item, max, .. } => {
            let a = v.as_array().filter(|a| a.len() <= *max).ok_or_else(|| format!("{path} must be a list of at most {max}"))?;
            let mut out = Vec::with_capacity(a.len());
            for (i, x) in a.iter().enumerate() {
                // A left-out optional item stays in the list, as null.
                out.push(check_value(item, Some(x), &format!("{path}[{i}]"))?.unwrap_or(Value::Null));
            }
            Value::Array(out)
        }
        Spec::Any { .. } => v.clone(),
        Spec::Cap => {
            if !v.as_str().is_some_and(is_cap) {
                return Err(format!("{path} must be 1 to {CAP_LENGTH} of a-z, 0-9, \".\", \"/\", \"-\""));
            }
            v.clone()
        }
        Spec::Rules { .. } => {
            let o = object(v)?;
            let mut out = Map::new();
            for (k, x) in o {
                if !is_rule_name(&k) {
                    return Err(format!("{path}.{k} is not a rule name"));
                }
                let kept = match x {
                    Value::Number(_) | Value::Bool(_) => x,
                    Value::String(s) => Value::String(utf16_prefix(&s, 64)),
                    _ => return Err(format!("{path}.{k} must be text, a number or true/false")),
                };
                out.insert(k, kept);
            }
            let out = Value::Object(out);
            if json_len(&out) > limits::RULES {
                return Err(format!("{path} is too long"));
            }
            out
        }
        Spec::FreeObj { .. } => Value::Object(object(v)?),
    }))
}

/// An object's fields in spec order, the others dropped.
fn check_fields(fields: &[(&str, Spec)], o: &Map<String, Value>, path: &str) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    for (k, s) in fields {
        if let Some(x) = check_value(s, o.get(*k), &format!("{path}.{k}"))? {
            out.insert((*k).to_owned(), x);
        }
    }
    Ok(out)
}

/// Why a client's message was refused: the error code (always [`ErrorCode::BadRequest`] from [`check_client`]) and
/// the message the server sends with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: ErrorCode,
    pub message: String,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Refusal {}

fn bad(message: impl Into<String>) -> Refusal {
    Refusal { code: ErrorCode::BadRequest, message: message.into() }
}

/// Validate one message from a client, already parsed JSON (`checkClient`): the message as kept (`type`, `id` when
/// given, its known fields checked and trimmed, the others dropped), or the refusal.
pub fn check_client(m: &Value) -> Result<Value, Refusal> {
    let o = m.as_object().ok_or_else(|| bad("A message is a JSON object."))?;
    let ty = o.get("type");
    // The type must be text (server protocol 0.4.4): a list such as ["race"] would read as "race" as a property name
    // and skip the race check. The message names it as `String(type)`.
    let key = js_string(ty);
    let fields = ty.and_then(Value::as_str).and_then(|_| fields_of(CLIENT_MESSAGES, &key)).ok_or_else(|| bad(format!("Unknown message type {}.", utf16_prefix(&key, 20))))?;
    let id = o.get("id");
    if let Some(id) = id {
        if !as_integer(id).is_some_and(|x| (0.0..=0x7fff_ffff as f64).contains(&x)) {
            return Err(bad("id must be a whole number."));
        }
    }
    let mut out = check_fields(fields, o, &key).map_err(bad)?;
    if ty.and_then(Value::as_str) == Some("race") {
        let e = check_race_event(o.get("e")).map_err(bad)?;
        out.insert("e".into(), e);
    }
    let mut message = Map::new();
    message.insert("type".into(), ty.cloned().unwrap_or(Value::Null));
    if let Some(id) = id {
        message.insert("id".into(), id.clone());
    }
    message.extend(out);
    Ok(Value::Object(message))
}

/// Validate one race event, the `e` of a `race` message (`checkRaceEvent`): the event as kept, or why it is refused.
pub fn check_race_event(e: Option<&Value>) -> Result<Value, String> {
    let not_event = || "race.e.kind is not a race event".to_owned();
    let o = e.and_then(Value::as_object).ok_or_else(not_event)?;
    let kind = o.get("kind").and_then(Value::as_str).ok_or_else(not_event)?;
    let fields = fields_of(RACE_EVENT_FIELDS, kind).ok_or_else(not_event)?;
    let out = check_fields(fields, o, &format!("race.e({kind})"))?;
    if kind == "positions" && out["positions"].as_array().is_some_and(|a| a.iter().any(|p| p.as_array().is_some_and(|p| p.len() != 3))) {
        return Err("positions are [x, y, z]".into());
    }
    let mut event = Map::new();
    event.insert("kind".into(), Value::String(kind.to_owned()));
    event.extend(out);
    Ok(Value::Object(event))
}

// ---- Truck state, binary ----

/// The state frame's kind byte (`STATE_FRAME`).
pub const STATE_FRAME: u8 = 1;
/// The state frame's size (`STATE_SIZE`).
pub const STATE_SIZE: usize = 68;
/// The most state frames a client may send per second for each truck it owns (`STATE_MAX_HZ`).
pub const STATE_MAX_HZ: u32 = 30;

/// One truck's state frame (PROTOCOL.md "Truck state"), the fields of [`encode_state`] and [`decode_state`]. The serde
/// form is the JavaScript's object.
///
/// ```text
///   0 u8 kind (1)   1 u8 vehicle   2 u16 seq   4 u32 sender clock (ms, wraps)
///   8 f32 x3 position (ft)   20 f32 x3 body velocity (ft/s)   32 f32 x3 angles (rad: theta, phi, psi as packet 0x02)
///   44 f32 steer (rad)   48 f32 throttle   52 f32 rear brake   56 f32 front brake (0 to 1)
///   60 s8 gear (1 P, 2 R, 3 N, 4 and up forward)   61 u8 flags (bit 0 automatic gearbox)   62 u16 reserved (0)
///   64 f32 score (Summit)
/// ```
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateFrame {
    pub vehicle: u8,
    pub seq: u16,
    pub time: u32,
    pub pos: [f32; 3],
    pub bvel: [f32; 3],
    pub euler: [f32; 3],
    pub steer: f32,
    pub throttle: f32,
    pub brake_rear: f32,
    pub brake_front: f32,
    pub gear: i8,
    pub auto_shift: bool,
    pub score: f32,
}

/// One truck's state as its 68 bytes (`encodeState`).
pub fn encode_state(s: &StateFrame) -> [u8; STATE_SIZE] {
    let mut b = [0u8; STATE_SIZE];
    let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
    put(0, &[STATE_FRAME, s.vehicle]);
    put(2, &s.seq.to_le_bytes());
    put(4, &s.time.to_le_bytes());
    for (at, v) in [(8, s.pos), (20, s.bvel), (32, s.euler)] {
        for (i, x) in v.iter().enumerate() {
            put(at + 4 * i, &x.to_le_bytes());
        }
    }
    for (at, x) in [(44, s.steer), (48, s.throttle), (52, s.brake_rear), (56, s.brake_front), (64, s.score)] {
        put(at, &x.to_le_bytes());
    }
    put(60, &[s.gear as u8, s.auto_shift as u8, 0, 0]);
    b
}

/// The fields of a state frame (`decodeState`), or `None` when it is not one: the wrong size or kind, or a number
/// not finite.
pub fn decode_state(b: &[u8]) -> Option<StateFrame> {
    if b.len() != STATE_SIZE || b[0] != STATE_FRAME {
        return None;
    }
    let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().expect("in the frame"));
    let f3 = |at: usize| [f(at), f(at + 4), f(at + 8)];
    let s = StateFrame {
        vehicle: b[1],
        seq: u16::from_le_bytes([b[2], b[3]]),
        time: u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
        pos: f3(8),
        bvel: f3(20),
        euler: f3(32),
        steer: f(44),
        throttle: f(48),
        brake_rear: f(52),
        brake_front: f(56),
        gear: b[60] as i8,
        auto_shift: b[61] & 1 != 0,
        score: f(64),
    };
    let nums = s.pos.iter().chain(&s.bvel).chain(&s.euler).chain(&[s.steer, s.throttle, s.brake_rear, s.brake_front, s.score]).all(|x| x.is_finite());
    nums.then_some(s)
}

/// Whether sequence number `a` is newer than `b`, u16 wrapping (`seqNewer`).
pub fn seq_newer(a: u16, b: u16) -> bool {
    let d = a.wrapping_sub(b);
    d != 0 && d < 0x8000
}

// ---- Relay frames, binary (relay rooms only) ----

/// A relay frame's first byte (`RELAY_TAG`); a state frame's is [`STATE_FRAME`].
pub const RELAY_TAG: u8 = 0xc3;
/// A relay frame's header: tag, flags, a u16 member id (`RELAY_HEADER`).
pub const RELAY_HEADER: usize = 4;
/// The most payload bytes one relay frame may carry (`RELAY_MAX_PAYLOAD`).
pub const RELAY_MAX_PAYLOAD: usize = 1200;
/// Flags bit 0: the sender meant the frame to be delivered reliably (`RELAY_RELIABLE`).
pub const RELAY_RELIABLE: u8 = 1;
/// The most payload bytes a reliable relay frame may carry (`RELAY_MAX_RELIABLE`): udpnet's own reliable limit
/// (OUTREL_MAXLEN), so one game packet never needs two layouts.
pub const RELAY_MAX_RELIABLE: usize = 1024;
/// The relay's rate per connection in bytes of whole frames, header included (`RELAY_RATE`): sustained per second.
pub const RELAY_BYTES_PER_SECOND: u32 = 49152;
/// The relay's burst (`RELAY_RATE.burst`).
pub const RELAY_BURST: u32 = 65536;

/// The most payload bytes a relay frame with these flags may carry (`relayMaxPayload`).
pub fn relay_max_payload(flags: u8) -> usize {
    if flags & RELAY_RELIABLE != 0 {
        RELAY_MAX_RELIABLE
    } else {
        RELAY_MAX_PAYLOAD
    }
}

/// A relay frame (`decodeRelay`'s result): the flags (the client's own; the server passes them on), the member and
/// the payload. From a client, `member` is the member it is for, 0 for every other member of the room; from the
/// server, the member who sent it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayFrame<'a> {
    pub flags: u8,
    pub member: u16,
    pub payload: &'a [u8],
}

/// A relay payload over its limit (`encodeRelay` throws a RangeError).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayTooLong {
    pub reliable: bool,
    pub max: usize,
}

impl fmt::Display for RelayTooLong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "A {}relay payload is at most {} bytes.", if self.reliable { "reliable " } else { "" }, self.max)
    }
}

impl std::error::Error for RelayTooLong {}

/// A relay frame's bytes (`encodeRelay`): tag, flags, u16 member, the payload (at most 1200 bytes, 1024 reliable).
pub fn encode_relay(flags: u8, member: u16, payload: &[u8]) -> Result<Vec<u8>, RelayTooLong> {
    let max = relay_max_payload(flags);
    if payload.len() > max {
        return Err(RelayTooLong { reliable: flags & RELAY_RELIABLE != 0, max });
    }
    let mut b = Vec::with_capacity(RELAY_HEADER + payload.len());
    b.push(RELAY_TAG);
    b.push(flags);
    b.extend_from_slice(&member.to_le_bytes());
    b.extend_from_slice(payload);
    Ok(b)
}

/// A relay frame from its bytes, the payload a view into them (`decodeRelay`), or `None` when it is not a valid one.
pub fn decode_relay(b: &[u8]) -> Option<RelayFrame<'_>> {
    if b.len() < RELAY_HEADER || b[0] != RELAY_TAG || b.len() > RELAY_HEADER + relay_max_payload(b[1]) {
        return None;
    }
    Some(RelayFrame { flags: b[1], member: u16::from_le_bytes([b[2], b[3]]), payload: &b[RELAY_HEADER..] })
}

#[cfg(test)]
mod tests {
    use super::js_number;

    #[test]
    fn numbers_as_javascript_writes_them() {
        for (x, s) in [
            (1e21, "1e+21"),
            (1.5e21, "1.5e+21"),
            (1e20, "100000000000000000000"),
            (0.000001, "0.000001"),
            (1e-7, "1e-7"),
            (1.25e-7, "1.25e-7"),
            (-0.5, "-0.5"),
            (123.456, "123.456"),
            (5.0, "5"),
            (0.1, "0.1"),
            (1.0 / 3.0, "0.3333333333333333"),
            (f64::MAX, "1.7976931348623157e+308"),
            (5e-324, "5e-324"),
        ] {
            assert_eq!(js_number(x), s);
        }
    }
}
