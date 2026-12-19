//! Chat in a network race, ported from OpenMTM2 `src/game/chat.js`: what the race shows, how lines collapse in the
//! feed, the typed commands, the channels and the gamepad's quick-message wheel. The game keeps a 20-line in-race
//! buffer and has View Next and View Prev Chat keys to read back through it (MONSTER_EXE_ANALYSIS.md 11 and 14); the
//! feed over the race fades as an FPS game's does.
//!
//! The settings (`settings.net`: `chat`, `chatLines`, `chatFadeS`, `muted`) are read by `options_lists::chat_settings`
//! (`chatSettings`); `set_muted` is there too. Pure: no IO, no clock (times are given in ms).

pub use crate::options_lists::{chat_settings, set_muted, ChatSettings, CHAT_MODES};

/// The game's in-race buffer, the history the open chat box scrolls through (`CHAT_HISTORY`).
pub const CHAT_HISTORY: usize = 20;
/// A run of lines from one sender longer than this pushes out its own oldest (`CHAT_RUN`).
pub const CHAT_RUN: usize = 3;
/// The longest line a classic session carries (the game's 0x80 packet holds 81 characters) (`CHAT_MAX.classic`).
pub const CHAT_MAX_CLASSIC: usize = 81;
/// The longest line a room carries (`CHAT_MAX.rooms`).
pub const CHAT_MAX_ROOMS: usize = 160;

/// A line of the chat: a player's, ours, or a notice (app/net.js's `log` entries).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatLine {
    /// The sender's id in the session (a member id or DPID); `None` for a notice.
    pub from: Option<u32>,
    pub name: String,
    pub text: String,
    pub priority: bool,
    pub private: bool,
    pub team: bool,
    pub quick: bool,
    pub own: bool,
    pub notice: bool,
    /// A notice's code (`left`, `joined`, ...), and whom it is about, so a player leaving is told once.
    pub code: Option<String>,
    pub who: Option<String>,
    /// Already told in the race's caption (the race's own "gone").
    pub told: bool,
}

impl ChatLine {
    /// A notice (`{ name: "", text, notice: true }`).
    pub fn notice(text: impl Into<String>) -> ChatLine {
        ChatLine { text: text.into(), notice: true, ..ChatLine::default() }
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Whether `name` is muted (`isMuted`): by name, any case.
pub fn is_muted(muted: &[String], name: &str) -> bool {
    !name.is_empty() && muted.iter().any(|m| same_name(m, name))
}

/// Whether the race shows `line` under chat mode `mode` (`chatShown`). Notices and one's own lines always show while
/// chat is on.
pub fn chat_shown(line: &ChatLine, mode: &str) -> bool {
    match mode {
        "off" => false,
        "team" => line.notice || line.own || line.private || line.team,
        _ => true,
    }
}

/// One line in the feed: the line, how many times it came in a row, when it last came (ms).
#[derive(Debug, Clone, PartialEq)]
pub struct FeedItem {
    pub line: ChatLine,
    pub count: u32,
    pub at: f64,
}

/// Who a line is from, for repeats and runs (`key`): a notice is nobody's.
fn feed_key(l: &ChatLine) -> Option<String> {
    if l.notice {
        return None;
    }
    Some(l.from.map(|f| f.to_string()).unwrap_or_else(|| l.name.clone()))
}

/// The feed with `line` added at `now` (ms) (`feedAdd`): a line repeating the one before it from the same sender adds
/// to its count ("gg x3"); a run of more than [`CHAT_RUN`] lines from one sender drops the run's oldest; then the
/// oldest past `max` go.
pub fn feed_add(feed: &[FeedItem], line: ChatLine, now: f64, max: usize) -> Vec<FeedItem> {
    let mut out = feed.to_vec();
    let repeat = out.last().is_some_and(|last| {
        !line.notice && feed_key(&last.line) == feed_key(&line) && last.line.text == line.text && last.line.private == line.private && last.line.team == line.team
    });
    if repeat {
        let last = out.last_mut().expect("a last line");
        last.count += 1;
        last.at = now;
    } else {
        let notice = line.notice;
        let key = feed_key(&line);
        out.push(FeedItem { line, count: 1, at: now });
        if !notice {
            let run = out.iter().rev().take_while(|i| feed_key(&i.line) == key).count();
            if run > CHAT_RUN {
                let at = out.len() - run;
                out.remove(at);
            }
        }
    }
    while out.len() > max {
        out.remove(0);
    }
    out
}

/// The feed's items still shown at `now`: those added within `fade_s` seconds (`feedLive`).
pub fn feed_live(feed: &[FeedItem], now: f64, fade_s: f64) -> Vec<FeedItem> {
    feed.iter().filter(|i| now - i.at < fade_s * 1000.0).cloned().collect()
}

/// How far an item has faded at `now` (`feedOpacity`): 1 shown, falling to 0 over its last second.
pub fn feed_opacity(at: f64, now: f64, fade_s: f64) -> f64 {
    ((fade_s * 1000.0 - (now - at)) / 1000.0).clamp(0.0, 1.0)
}

/// The channels the open box offers, in Tab order (`chatChannels`): everyone, the team (when there is one), a reply
/// (when there is someone to reply to).
pub fn chat_channels(team: bool, reply: bool) -> Vec<&'static str> {
    let mut v = vec!["all"];
    if team {
        v.push("team");
    }
    if reply {
        v.push("reply");
    }
    v
}

/// The channel after `current` (Tab), round the list (`nextChannel`).
pub fn next_channel(current: &str, available: &[&'static str]) -> &'static str {
    let i = available.iter().position(|c| *c == current);
    match i {
        Some(i) => available.get((i + 1) % available.len()).copied().unwrap_or("all"),
        None => available.first().copied().unwrap_or("all"),
    }
}

/// What a typed line asks (`parseChat`'s `{ kind, ... }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Say(String),
    Whisper { name: String, text: String },
    Reply(String),
    Team(String),
    Mute(String),
    Unmute(String),
    Help,
    /// An unknown command, by its name.
    Unknown(String),
    /// A command missing its words.
    Usage(String),
    /// `/w` to a name no player has: the first word.
    NoPlayer(String),
}

/// `parseChat(input, names)`: a typed line, or a command:
///   /w name text  /msg name text   a private line to the player whose name the rest starts with (longest name first)
///   /r text                        a private reply to the last player who sent one
///   /t text  /team text            a team line
///   /a text  /all text             a line to everyone
///   /mute name  /unmute name       leave a player's lines out, or put them back
///   /help  /?                      the commands
/// `names` are the other players' names, for /w and /mute.
pub fn parse_chat(input: &str, names: &[String]) -> Said {
    let text = input.trim();
    if !text.starts_with('/') || text.starts_with("//") {
        return Said::Say(if text.starts_with("//") { text[1..].to_string() } else { text.to_string() });
    }
    let space = text.find(char::is_whitespace);
    let command = match space {
        None => text[1..].to_lowercase(),
        Some(s) => text[1..s].to_lowercase(),
    };
    let rest = space.map(|s| text[s..].trim()).unwrap_or("");
    // The player `rest` starts with, the longest name that fits, and what follows it.
    let named = || -> Option<(String, String)> {
        let mut sorted: Vec<&String> = names.iter().collect();
        sorted.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
        sorted.into_iter().find_map(|n| {
            let len = n.chars().count();
            let head: String = rest.chars().take(len).collect();
            let next = rest.chars().nth(len);
            (same_name(&head, n) && rest.chars().count() >= len && next.is_none_or(char::is_whitespace)).then(|| (n.clone(), rest.chars().skip(len).collect::<String>().trim().to_string()))
        })
    };
    match command.as_str() {
        "w" | "msg" | "whisper" => match named() {
            None if rest.is_empty() => Said::Usage(command),
            None => Said::NoPlayer(rest.split(char::is_whitespace).next().unwrap_or("").to_string()),
            Some((_, after)) if after.is_empty() => Said::Usage(command),
            Some((name, after)) => Said::Whisper { name, text: after },
        },
        "r" | "reply" if !rest.is_empty() => Said::Reply(rest.to_string()),
        "t" | "team" if !rest.is_empty() => Said::Team(rest.to_string()),
        "a" | "all" if !rest.is_empty() => Said::Say(rest.to_string()),
        "r" | "reply" | "t" | "team" | "a" | "all" => Said::Usage(command),
        "mute" | "unmute" => {
            if rest.is_empty() {
                return Said::Usage(command);
            }
            let name = named().map(|(n, _)| n).unwrap_or_else(|| rest.to_string());
            if command == "mute" {
                Said::Mute(name)
            } else {
                Said::Unmute(name)
            }
        }
        "help" | "?" => Said::Help,
        _ => Said::Unknown(command),
    }
}

/// The commands' help, one line each (shown as notices) (`CHAT_HELP`).
pub const CHAT_HELP: [&str; 3] = [
    "/w name text: a private line. /r text: reply to the last private line.",
    "/t text: to your team. /a text: to everyone. Tab changes who the box sends to.",
    "/mute name and /unmute name: leave a player's lines out. Page Up and Page Down scroll back.",
];

/// The quick messages of the gamepad's wheel, clockwise from the top (`QUICK_MESSAGES`).
pub const QUICK_MESSAGES: [&str; 8] = ["Good race!", "Nice one!", "Go go go!", "Wait for me!", "Sorry!", "Help!", "Thanks!", "Rematch?"];

/// The wheel's slot a stick at (`x`, `y`) points to (`count` slots clockwise from the top, y down as a pad reports it),
/// or `None` while it rests inside `dead` of the centre (`wheelSlot`'s -1).
pub fn wheel_slot(x: f64, y: f64, count: usize, dead: f64) -> Option<usize> {
    if x.hypot(y) < dead {
        return None;
    }
    let tau = std::f64::consts::TAU;
    let angle = (x.atan2(-y) + tau) % tau;
    Some(((angle / (tau / count as f64)).round() as usize) % count)
}

/// The announcer's name on his text commentary lines in a single-player race's chat box (`ANNOUNCER`).
pub const ANNOUNCER: &str = "Army";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::NetSettings;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    // tests/chat.test.mjs
    #[test]
    fn chat_settings_defaults_old_on_and_off_ranges_kept() {
        let d = chat_settings(&NetSettings::default());
        assert_eq!((d.mode, d.lines, d.fade_s, d.muted.len()), ("all", 6, 8, 0));
        let of = |v: serde_json::Value| chat_settings(&serde_json::from_value::<NetSettings>(v).unwrap());
        assert_eq!(of(serde_json::json!({ "chat": false })).mode, "off");
        assert_eq!(of(serde_json::json!({ "chat": true })).mode, "all");
        assert_eq!(of(serde_json::json!({ "chat": "team" })).mode, "team");
        assert_eq!(of(serde_json::json!({ "chat": "loud" })).mode, "all");
        assert_eq!(of(serde_json::json!({ "chatLines": 40 })).lines, 10);
        assert_eq!(of(serde_json::json!({ "chatFadeS": 1 })).fade_s, 4);
        assert_eq!(of(serde_json::json!({ "muted": ["Rex", 4, " "] })).muted, vec!["Rex".to_string()]);
    }

    #[test]
    fn muting_is_by_name_any_case_each_name_once() {
        let muted = set_muted(&[], "Rex", true);
        let muted = set_muted(&muted, "rex ", true);
        assert_eq!(muted, vec!["rex".to_string()]);
        assert!(is_muted(&muted, "REX"));
        assert!(set_muted(&muted, "Rex", false).is_empty());
    }

    #[test]
    fn what_each_chat_mode_shows_over_the_race() {
        let say = ChatLine { name: "Rex".into(), text: "hi".into(), ..Default::default() };
        let team = ChatLine { team: true, ..say.clone() };
        let whisper = ChatLine { private: true, ..say.clone() };
        let notice = ChatLine::notice("x");
        let all = [&say, &team, &whisper, &notice];
        assert_eq!(all.map(|l| chat_shown(l, "all")), [true; 4]);
        assert_eq!(all.map(|l| chat_shown(l, "team")), [false, true, true, true]);
        assert_eq!(all.map(|l| chat_shown(l, "off")), [false; 4]);
    }

    #[test]
    fn the_feed_repeats_count_up_runs_are_held_the_oldest_go_lines_fade() {
        let line = |from: u32, text: &str| ChatLine { from: Some(from), name: format!("P{from}"), text: text.into(), ..Default::default() };
        let mut feed = Vec::new();
        feed = feed_add(&feed, line(1, "gg"), 0.0, 6);
        feed = feed_add(&feed, line(1, "gg"), 100.0, 6);
        feed = feed_add(&feed, line(1, "gg"), 200.0, 6);
        assert_eq!(feed.len(), 1);
        assert_eq!(feed[0].count, 3);
        assert_eq!(feed[0].at, 200.0, "a repeat keeps the line up");
        for i in 0..5 {
            feed = feed_add(&feed, line(2, &format!("spam {i}")), 300.0 + i as f64, 6);
        }
        assert_eq!(feed.iter().filter(|i| i.line.from == Some(2)).count(), CHAT_RUN);
        assert_eq!(feed.last().unwrap().line.text, "spam 4");
        for i in 0..8 {
            feed = feed_add(&feed, line(3 + i, "hi"), 400.0 + i as f64, 6);
        }
        assert_eq!(feed.len(), 6);
        assert_eq!(feed_opacity(0.0, 7000.0, 8.0), 1.0);
        assert_eq!(feed_opacity(0.0, 7500.0, 8.0), 0.5);
        let items = vec![FeedItem { line: line(1, "a"), count: 1, at: 0.0 }, FeedItem { line: line(1, "b"), count: 1, at: 5000.0 }];
        let live = feed_live(&items, 8000.0, 8.0);
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].at, 5000.0);
    }

    #[test]
    fn typed_commands_whisper_to_the_longest_name_reply_team_mute_help() {
        let n = names(&["Rex", "Rex Junior", "Mud Dog"]);
        assert_eq!(parse_chat("hello", &[]), Said::Say("hello".into()));
        assert_eq!(parse_chat("//slash", &[]), Said::Say("/slash".into()));
        assert_eq!(parse_chat("/w Rex Junior nice jump", &n), Said::Whisper { name: "Rex Junior".into(), text: "nice jump".into() });
        assert_eq!(parse_chat("/w rex hi", &n), Said::Whisper { name: "Rex".into(), text: "hi".into() });
        assert_eq!(parse_chat("/w Nobody hi", &n), Said::NoPlayer("Nobody".into()));
        assert_eq!(parse_chat("/w Rex", &n), Said::Usage("w".into()));
        assert_eq!(parse_chat("/r ok", &[]), Said::Reply("ok".into()));
        assert_eq!(parse_chat("/t go left", &[]), Said::Team("go left".into()));
        assert_eq!(parse_chat("/all gg", &[]), Said::Say("gg".into()));
        assert_eq!(parse_chat("/mute mud dog", &n), Said::Mute("Mud Dog".into()));
        assert_eq!(parse_chat("/unmute Gone", &n), Said::Unmute("Gone".into()));
        assert_eq!(parse_chat("/help", &[]), Said::Help);
        assert_eq!(parse_chat("/dance", &[]), Said::Unknown("dance".into()));
    }

    #[test]
    fn channels_all_then_team_and_reply_when_there_are_such() {
        assert_eq!(chat_channels(false, false), vec!["all"]);
        let both = chat_channels(true, true);
        assert_eq!(both, vec!["all", "team", "reply"]);
        assert_eq!(next_channel("all", &both), "team");
        assert_eq!(next_channel("reply", &both), "all");
        assert_eq!(next_channel("team", &["all"]), "all");
    }

    #[test]
    fn the_quick_message_wheel_clockwise_from_the_top_nothing_at_rest() {
        let slot = |x, y| wheel_slot(x, y, QUICK_MESSAGES.len(), 0.5);
        assert_eq!(slot(0.0, 0.0), None);
        assert_eq!(slot(0.2, -0.2), None);
        assert_eq!(slot(0.0, -1.0), Some(0));
        assert_eq!(slot(1.0, 0.0), Some(2));
        assert_eq!(slot(0.0, 1.0), Some(4));
        assert_eq!(slot(-1.0, 0.0), Some(6));
        assert_eq!(slot(-0.7, -0.7), Some(7));
        assert_eq!(QUICK_MESSAGES.len(), 8);
    }

    #[test]
    fn a_single_player_race_has_the_box_unless_off_or_the_caption_bar() {
        let mut s = crate::settings::Settings::default();
        assert!(crate::options_lists::solo_chat_on(&s));
        s.solo_chat = false;
        assert!(!crate::options_lists::solo_chat_on(&s));
        s.solo_chat = true;
        s.caption_bar = true;
        assert!(!crate::options_lists::solo_chat_on(&s));
    }
}
