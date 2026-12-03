//! `POD.INI`: which archives the game mounts, in priority order. Ports OpenMTM2 `src/install/pod-ini.js`.
//!
//! A count followed by that many names, any whitespace between tokens; names compared without case; paths
//! relative to the game folder, `\` or `/`. The first archive listed wins a path.
//!
//! Departs from OpenMTM2 in two ways, for the files KPodman and OMC's Kpodman lite write (one path a line, CRLF):
//! when the count is alone on the first line, at least that many lines follow and a name holds a space, each line
//! is one name, so a path with spaces reads whole; and an absolute path (an archive outside the game folder, from
//! Kpodman lite's extra POD folders) is mounted where it is (`crate::install::find_listed`).

/// The key relative paths are compared by: forward slashes, no leading slash, upper case. `installPathKey`.
pub fn install_path_key(path: &str) -> String {
    let p = path.replace('\\', "/");
    openphotex::text::js_trim(p.trim_start_matches('/')).to_uppercase()
}

/// A parsed `POD.INI`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PodIni {
    pub declared: usize,
    /// The names as listed, with `/` separators, duplicates dropped.
    pub paths: Vec<String>,
    /// `install_path_key` of each of `paths`.
    pub keys: Vec<String>,
    pub warnings: Vec<String>,
}

/// `parsePodIni`. Control bytes count as whitespace: the stock file ends with a DOS end-of-file byte.
pub fn parse_pod_ini(text: &str) -> PodIni {
    let tokens = by_lines(text).unwrap_or_else(|| {
        text.split(|c: char| openphotex::text::is_js_whitespace(c) || (c as u32) <= 0x1f).filter(|t| !t.is_empty()).collect()
    });
    let Some(declared) = tokens.first().and_then(|t| parse_int_prefix(t)).filter(|&n| n >= 0) else {
        return PodIni { warnings: vec!["POD.INI does not start with a count".into()], ..Default::default() };
    };
    let declared = declared as usize;
    let names = &tokens[1..tokens.len().min(1 + declared)];
    let mut warnings = Vec::new();
    if names.len() < declared {
        warnings.push(format!("POD.INI declares {declared} archives but lists {}", names.len()));
    }
    if tokens.len() > 1 + declared {
        warnings.push(format!("POD.INI has {} entries beyond its count; ignored", tokens.len() - 1 - declared));
    }
    let (mut paths, mut keys) = (Vec::new(), Vec::<String>::new());
    for name in names {
        let key = install_path_key(name);
        if keys.contains(&key) {
            warnings.push(format!("POD.INI lists {name} twice; the first one is used"));
            continue;
        }
        paths.push(name.replace('\\', "/"));
        keys.push(key);
    }
    PodIni { declared, paths, keys, warnings }
}

/// The file one name a line, when it is written so and it matters: the count alone on its first line, at least that
/// many non-blank lines after it, and a name with a space. `None` otherwise (the names are then split at any
/// whitespace, as OpenMTM2 does).
fn by_lines(text: &str) -> Option<Vec<&str>> {
    fn trim(l: &str) -> &str {
        l.trim_matches(|c: char| openphotex::text::is_js_whitespace(c) || (c as u32) <= 0x1f)
    }
    let mut lines = text.split(['\n', '\r']).map(trim).filter(|l| !l.is_empty());
    let first = lines.next()?;
    let declared = usize::try_from(parse_int_prefix(first)?).ok()?;
    if first.chars().any(openphotex::text::is_js_whitespace) {
        return None;
    }
    let names: Vec<&str> = lines.collect();
    (names.len() >= declared && names.iter().any(|n| n.chars().any(openphotex::text::is_js_whitespace)))
        .then(|| std::iter::once(first).chain(names).collect())
}

/// `Number.parseInt(token, 10)`: an optional sign and the leading decimal digits; `None` for NaN.
fn parse_int_prefix(token: &str) -> Option<i64> {
    let (sign, rest) = match token.as_bytes().first() {
        Some(b'-') => (-1, &token[1..]),
        Some(b'+') => (1, &token[1..]),
        _ => (1, token),
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i64>().ok().map(|n| sign * n)
}

/// The archives the game mounts when `POD.INI` is missing (a development layout). `DEFAULT_POD_LIST`.
pub const DEFAULT_POD_LIST: [&str; 4] = ["system/startup.pod", "system/truck.pod", "system/game.pod", "system/ui.pod"];

#[cfg(test)]
mod tests {
    use super::*;

    // The cases of OpenMTM2 tests/install.test.mjs.
    #[test]
    fn reads_the_count_and_names_in_order_any_whitespace() {
        let ini = parse_pod_ini("3\r\nstartup.pod\r\nmusic.pod\r\nsystem\\ui.pod\r\n");
        assert_eq!(ini.declared, 3);
        assert_eq!(ini.paths, ["startup.pod", "music.pod", "system/ui.pod"]);
        assert_eq!(ini.keys, ["STARTUP.POD", "MUSIC.POD", "SYSTEM/UI.POD"]);
        assert!(ini.warnings.is_empty());
    }

    #[test]
    fn reports_short_lists_extra_names_and_duplicates() {
        assert!(parse_pod_ini("4 a.pod b.pod").warnings[0].contains("declares 4 archives but lists 2"));
        assert!(parse_pod_ini("1 a.pod b.pod").warnings[0].contains("1 entries beyond its count"));
        let dup = parse_pod_ini("2 a.pod A.POD");
        assert_eq!(dup.keys, ["A.POD"]);
        assert!(dup.warnings[0].contains("twice"));
        assert!(parse_pod_ini("startup.pod").warnings[0].contains("count"));
        assert!(parse_pod_ini("1\r\na.pod\r\n\x1a").warnings.is_empty());
    }

    #[test]
    fn a_file_one_name_a_line_keeps_spaces_in_paths() {
        let ini = parse_pod_ini("3\r\nstartup.pod\r\nMy Pods/extra one.pod\r\n/Users/x/Extra Pods/b.pod\r\n\x1a");
        assert_eq!(ini.paths, ["startup.pod", "My Pods/extra one.pod", "/Users/x/Extra Pods/b.pod"]);
        assert!(ini.warnings.is_empty());
        // Names on one line, or fewer lines than the count, are split at whitespace as before.
        assert_eq!(parse_pod_ini("2\r\na.pod b.pod\r\n").paths, ["a.pod", "b.pod"]);
        assert_eq!(parse_pod_ini("3 a.pod\nb.pod c.pod").paths, ["a.pod", "b.pod", "c.pod"]);
        assert!(parse_pod_ini("1\r\na b.pod\r\nc.pod\r\n").warnings[0].contains("1 entries beyond its count"));
    }

    #[test]
    fn install_path_key_ignores_case_and_slash_style() {
        assert_eq!(install_path_key("\\System\\Startup.pod"), "SYSTEM/STARTUP.POD");
    }
}
