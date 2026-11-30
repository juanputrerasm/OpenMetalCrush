//! The game's videos, ported from OpenMTM2 `src/game/videos.js` (MONSTER_EXE_ANALYSIS.md 2 and 5, "Results"): Smacker
//! files under `VIDEOS\`, listed in the `[Video]` section of `SYSTEM\EXTRAS.INI`. `StartScene` plays at launch; after
//! a race `Win` (first place), `Lose` (last) or `Other` (between), with `WCW` appended after a Summit Rumble, one of the
//! list at random.

use std::collections::BTreeMap;

/// A video's path as the install keeps it: upper case, forward slashes, no leading `.\`.
pub fn video_path(path: &str) -> String {
    let p = path.trim().replace('\\', "/");
    let p = p.strip_prefix("./").or_else(|| p.strip_prefix('/')).unwrap_or(&p);
    p.to_ascii_uppercase()
}

fn key_case(lower: &str) -> String {
    match lower {
        "startscene" => "StartScene",
        "demo" => "Demo",
        "win" => "Win",
        "lose" => "Lose",
        "other" => "Other",
        "winwcw" => "WinWCW",
        "losewcw" => "LoseWCW",
        "otherwcw" => "OtherWCW",
        _ => lower,
    }
    .to_string()
}

/// The `[Video]` lists of an EXTRAS.INI: `{ "StartScene": [...], "Win": [...] }`, each path as `video_path` gives
/// it. A list is its count key's entries (`Win=11`, `Win0` to `Win10`); without a count, its numbered keys from 0 while
/// they are there (0x4c51d0).
pub fn parse_video_lists(text: &str) -> BTreeMap<String, Vec<String>> {
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    let mut in_video = false;
    for raw in text.lines() {
        let line = raw.split(';').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
            in_video = line[1..line.len() - 1].trim().eq_ignore_ascii_case("video");
            continue;
        }
        if !in_video {
            continue;
        }
        if let Some(eq) = line.find('=').filter(|&eq| eq > 0) {
            values.insert(line[..eq].trim().to_ascii_lowercase(), line[eq + 1..].trim().to_string());
        }
    }
    let mut names: Vec<String> = values.keys().map(|k| k.trim_end_matches(|c: char| c.is_ascii_digit()).to_string()).collect();
    names.sort();
    names.dedup();
    let mut lists = BTreeMap::new();
    for lower in names {
        let count = values.get(&lower).and_then(|v| js_parse_int(v));
        let mut out = Vec::new();
        let mut i = 0usize;
        loop {
            let more = match count {
                Some(n) => (i as i64) < n,
                None => values.contains_key(&format!("{lower}{i}")),
            };
            if !more {
                break;
            }
            if let Some(path) = values.get(&format!("{lower}{i}")).filter(|p| !p.is_empty()) {
                out.push(video_path(path));
            }
            i += 1;
        }
        if !out.is_empty() {
            lists.insert(key_case(&lower), out);
        }
    }
    lists
}

/// `Number.parseInt(v, 10)`, None when it is not a number.
fn js_parse_int(v: &str) -> Option<i64> {
    let t = v.trim_start();
    let (sign, rest) = match t.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, t.strip_prefix('+').unwrap_or(t)),
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i64>().ok().map(|n| sign * n)
}

/// The list a race's video comes from: by the player's place among `count` trucks, the WCW one after a Summit Rumble.
pub fn race_video_key(place: usize, count: usize, summit: bool) -> String {
    let key = if place == 1 {
        "Win"
    } else if place == count {
        "Lose"
    } else {
        "Other"
    };
    if summit {
        format!("{key}WCW")
    } else {
        key.to_string()
    }
}

/// One video of a list at random, among those `has(path)` says the install has; None when there is none.
pub fn pick_video(lists: &BTreeMap<String, Vec<String>>, key: &str, has: impl Fn(&str) -> bool, random: crate::sound_model::Random) -> Option<String> {
    let list: Vec<&String> = lists.get(key)?.iter().filter(|p| has(p)).collect();
    if list.is_empty() {
        return None;
    }
    let k = ((random() * list.len() as f64).floor() as usize).min(list.len() - 1);
    Some(list[k].clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    const INI: &str = "[Video]\r\nStartScene=2\r\nStartScene0=Videos\\MSLogo.smk\r\nStartScene1=Videos\\TRI.smk\r\nStartScene2=Videos\\Open.smk\r\n\nDemo=0\r\nDemo0=Videos\\Open.smk\r\nWin=2\r\nWin0=Videos\\Win\\win01.smk\r\nWin1=Videos\\Win\\win03.smk\r\n\nLoseWCW0=Videos\\LoseWCW\\lose11.smk\r\nLoseWCW1=Videos\\LoseWCW\\lose17.smk\r\n[Other]\r\nWin0=nope.smk\r\n";

    #[test]
    fn extras_ini_lists() {
        let lists = parse_video_lists(INI);
        assert_eq!(lists["StartScene"], ["VIDEOS/MSLOGO.SMK", "VIDEOS/TRI.SMK"], "the count is 2: the third is not played");
        assert_eq!(lists["Win"], ["VIDEOS/WIN/WIN01.SMK", "VIDEOS/WIN/WIN03.SMK"]);
        assert_eq!(lists["LoseWCW"], ["VIDEOS/LOSEWCW/LOSE11.SMK", "VIDEOS/LOSEWCW/LOSE17.SMK"], "no count: keys from 0 while there");
        assert!(!lists.contains_key("Demo"), "a count of 0 is no list");
        assert_eq!(video_path(".\\Videos\\x.smk"), "VIDEOS/X.SMK");
    }

    #[test]
    fn a_races_video() {
        assert_eq!(race_video_key(1, 8, false), "Win");
        assert_eq!(race_video_key(8, 8, false), "Lose");
        assert_eq!(race_video_key(4, 8, false), "Other");
        assert_eq!(race_video_key(1, 4, true), "WinWCW");
        assert_eq!(race_video_key(2, 2, true), "LoseWCW");
        let lists = parse_video_lists(INI);
        assert_eq!(pick_video(&lists, "Win", |p| p.ends_with("WIN03.SMK"), &mut || 0.0).as_deref(), Some("VIDEOS/WIN/WIN03.SMK"));
        assert_eq!(pick_video(&lists, "Other", |_| true, &mut || 0.0), None);
    }
}
