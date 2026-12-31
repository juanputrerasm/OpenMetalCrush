//! mtm2.com's catalog of tracks and trucks, as Community Patch 4 beta 0.55's Pod Manager reads it. Ports OpenMTM2
//! `src/game/pod-catalog.js` (docs/CP4_EXE_ANALYSIS.md 22 there) and the POD part of `src/shared/zip.js`
//! (`pods_in_zip`, inflating with OpenPhotex). Pure: the fetching and the writing are the app's
//! (`openmetalcrush::pod_downloads`).
//!
//! ```text
//! https://mtm2.com/api/catalog-version.json   { schema, generated, tracks: { etag, count, bytes }, trucks: {...} }
//! https://mtm2.com/api/catalog-tracks.json    { schema, kind: "track", generated, count, items: [...] }
//! https://mtm2.com/api/catalog-trucks.json    { schema, kind: "truck", ... }
//! ```

use openphotex::texture::inflate::inflate_raw;
use serde_json::Value;

/// Where the catalog lives (`CATALOG_API`).
pub const CATALOG_API: &str = "https://mtm2.com/api/";
/// The newest catalog schema read; a newer one is refused, as CP4 does.
pub const CATALOG_SCHEMA: i64 = 1;
/// The formats installed here: a ZIP, or an MTM2 Pack archive. "rar" and "exe" open on mtm2.com.
pub const INSTALLABLE_FORMATS: [&str; 2] = ["zip", "m2pod"];
/// The largest download unpacked (CP4: "This download is too big to unpack (over 2 GB)").
pub const MAX_UNPACKED: u64 = 2 * 1024 * 1024 * 1024;
/// The game's own archives, which a download may never replace.
pub const GAME_PODS: [&str; 8] = ["STARTUP.POD", "UI.POD", "GAME.POD", "TRUCK.POD", "TRUCK2.POD", "SOUND.POD", "COCKPIT.POD", "FIXMORE4.POD"];
/// The longest POD name `pod.ini` takes.
pub const MAX_POD_NAME: usize = 79;
/// The newest `minbuild` installed: 0 any game, 1 MTM2 2.1's packs, 2 Community Patch 3, 3 Community Patch 4.
pub const SUPPORTED_MINBUILD: i64 = 3;
/// The folder new PODs go to, inside the game folder (CP4's default).
pub const DOWNLOAD_FOLDER: &str = "NewDownloads";

/// The catalog's two kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Track,
    Truck,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Track => "track",
            Kind::Truck => "truck",
        }
    }
}

pub fn version_url() -> String {
    format!("{CATALOG_API}catalog-version.json")
}

pub fn catalog_url(kind: Kind) -> String {
    format!("{CATALOG_API}catalog-{}s.json", kind.as_str())
}

/// One kind's line of `catalog-version.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KindVersion {
    pub etag: String,
    pub count: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CatalogVersion {
    pub schema: i64,
    pub generated: String,
    pub track: KindVersion,
    pub truck: KindVersion,
}

impl CatalogVersion {
    pub fn of(&self, kind: Kind) -> &KindVersion {
        match kind {
            Kind::Track => &self.track,
            Kind::Truck => &self.truck,
        }
    }
}

const NEWER: &str = "The mtm2.com catalog is newer than this game - update the game to browse it.";

fn num(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

/// `catalog-version.json`, checked (`parseCatalogVersion`).
pub fn parse_catalog_version(json: &str) -> Result<CatalogVersion, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("catalog is not valid JSON: {e}"))?;
    let Value::Object(o) = &v else { return Err("catalog is not a JSON object".into()) };
    let schema = num(o.get("schema"));
    if schema > CATALOG_SCHEMA {
        return Err(NEWER.into());
    }
    let part = |p: Option<&Value>| match p {
        Some(Value::Object(p)) => match p.get("etag") {
            Some(Value::String(etag)) => Some(KindVersion { etag: etag.clone(), count: num(p.get("count")).max(0) as u64, bytes: num(p.get("bytes")).max(0) as u64 }),
            _ => None,
        },
        _ => None,
    };
    match (part(o.get("tracks")), part(o.get("trucks"))) {
        (Some(track), Some(truck)) => Ok(CatalogVersion { schema: schema.max(1), generated: text(o.get("generated")), track, truck }),
        _ => Err("catalog-version.json has no etags".into()),
    }
}

/// One item, normalised (`normaliseItem`): POD names as listed, the SHA-256 in lower case.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CatalogItem {
    pub id: i64,
    pub kind: Option<Kind>,
    pub name: String,
    pub maker: String,
    pub r#type: String,
    pub date: String,
    pub year: i64,
    pub downloads: i64,
    pub minbuild: i64,
    pub size: Option<u64>,
    pub description: String,
    pub format: String,
    pub url: String,
    pub page: String,
    pub thumb: String,
    pub pic: String,
    pub sha256: String,
    pub pods: Vec<String>,
    /// The `.SIT` and `.TRK` files its PODs hold, bare and in upper case.
    pub files: Vec<String>,
    /// Each POD's checksum as players exchange it (packet 0x25), `None` when not known.
    pub podcrc: Vec<Option<u32>>,
}

fn item_of(raw: &Value, kind: Kind) -> Option<CatalogItem> {
    let Value::Object(o) = raw else { return None };
    let size = num(o.get("size"));
    let pods = match o.get("pods") {
        Some(Value::Array(a)) => a.iter().map(|p| text(Some(p)).trim().to_string()).filter(|p| !p.is_empty()).collect(),
        _ => Vec::new(),
    };
    let files = match o.get("files") {
        Some(Value::Array(a)) => a.iter().map(|f| text(Some(f)).rsplit(['/', '\\']).next().unwrap_or("").trim().to_uppercase()).filter(|f| !f.is_empty()).collect(),
        _ => Vec::new(),
    };
    let podcrc = match o.get("podcrc") {
        Some(Value::Array(a)) => a.iter().map(|c| c.as_u64().and_then(|c| u32::try_from(c).ok())).collect(),
        _ => Vec::new(),
    };
    Some(CatalogItem {
        id: num(o.get("id")),
        kind: Some(kind),
        name: text(o.get("name")),
        maker: text(o.get("maker")),
        r#type: text(o.get("type")),
        date: text(o.get("date")),
        year: num(o.get("year")),
        downloads: num(o.get("dl")),
        minbuild: num(o.get("minbuild")),
        size: (size > 0).then_some(size as u64),
        description: text(o.get("description")),
        format: text(o.get("format")).to_lowercase(),
        url: text(o.get("url")),
        page: text(o.get("page")),
        thumb: text(o.get("thumb")),
        pic: text(o.get("pic")),
        sha256: text(o.get("sha256")).to_lowercase(),
        pods,
        files,
        podcrc,
    })
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Catalog {
    pub kind: Option<Kind>,
    pub generated: String,
    pub items: Vec<CatalogItem>,
}

/// `catalog-<kind>s.json`, checked against the kind asked for (`parseCatalog`).
pub fn parse_catalog(json: &str, kind: Kind) -> Result<Catalog, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("catalog is not valid JSON: {e}"))?;
    let Value::Object(o) = &v else { return Err("catalog is not a JSON object".into()) };
    if num(o.get("schema")) > CATALOG_SCHEMA {
        return Err(NEWER.into());
    }
    if o.get("kind").and_then(Value::as_str) != Some(kind.as_str()) {
        return Err("catalog kind mismatch".into());
    }
    let Some(Value::Array(items)) = o.get("items") else { return Err("catalog has no items array".into()) };
    Ok(Catalog { kind: Some(kind), generated: text(o.get("generated")), items: items.iter().filter_map(|i| item_of(i, kind)).collect() })
}

/// A POD name that can be installed (`podNameOk`): a bare `.POD` file name, no folders, at most 79 characters. CP4
/// also refuses spaces; OMC's `pod.ini` takes one path a line, so a name with spaces installs here.
pub fn pod_name_ok(name: &str) -> bool {
    let bad = |c: char| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\t' | '\r' | '\n');
    name.len() > 4
        && name.len() <= MAX_POD_NAME
        && name.trim() == name
        && !name.starts_with('.')
        && !name.chars().any(bad)
        && name[name.len() - 4..].eq_ignore_ascii_case(".pod")
}

/// Whether an item can be installed here, and why not (`installVerdict`): `Ok(())` or the English message tag.
pub fn install_verdict(item: &CatalogItem, build: i64) -> Result<(), &'static str> {
    if !INSTALLABLE_FORMATS.contains(&item.format.as_str()) {
        return Err("The game can't install this one - open it on mtm2.com.");
    }
    if item.minbuild > build {
        return Err("This one needs a newer version of the game.");
    }
    if item.size.is_none() {
        return Err("This item's size is unknown - open it on mtm2.com.");
    }
    if item.sha256.len() != 64 || !item.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("The game can't install this one - open it on mtm2.com.");
    }
    if item.pods.is_empty() {
        return Err("The catalog lists no .POD for this item.");
    }
    for pod in &item.pods {
        if !pod_name_ok(pod) {
            return Err("The catalog's .POD name cannot be installed.");
        }
        if GAME_PODS.iter().any(|g| g.eq_ignore_ascii_case(pod)) {
            return Err("That is a game file - this download cannot replace it.");
        }
    }
    Ok(())
}

/// A file taken out of a download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unpacked {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// The PODs to install from an unpacked download, matched to the catalog's list (`matchDownload`): each listed POD by
/// its base name in any case, upper-cased; a POD the catalog does not list is left out; two different files of one
/// listed name refuse the download. Returns the PODs and the listed names missing.
pub fn match_download(item: &CatalogItem, files: Vec<Unpacked>) -> Result<(Vec<Unpacked>, Vec<String>), String> {
    let wanted: Vec<String> = item.pods.iter().map(|p| p.to_uppercase()).collect();
    let mut found: Vec<Unpacked> = Vec::new();
    for f in files {
        let base = f.name.replace('\\', "/").rsplit('/').next().unwrap_or("").to_uppercase();
        if !wanted.contains(&base) {
            continue;
        }
        if let Some(before) = found.iter().find(|u| u.name == base) {
            if before.bytes != f.bytes {
                let listed = item.pods.iter().find(|p| p.eq_ignore_ascii_case(&base)).cloned().unwrap_or(base);
                return Err(format!("This download contains two different copies of {listed}"));
            }
            continue;
        }
        found.push(Unpacked { name: base, bytes: f.bytes });
    }
    let missing = wanted.into_iter().filter(|w| !found.iter().any(|u| &u.name == w)).collect();
    Ok((found, missing))
}

/// The browser's sorts (`CATALOG_SORTS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Newest,
    Downloads,
    Name,
    Maker,
}

/// What the browser shows (`browse`'s options).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Browse {
    pub query: String,
    pub r#type: String,
    pub sort: Sort,
    pub installable: bool,
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// The indices of `items` filtered and sorted for the browser (`browse`): every word of `query` must be in the name,
/// the maker or a listed POD name, in any case.
pub fn browse(items: &[CatalogItem], b: &Browse, build: i64) -> Vec<usize> {
    let words: Vec<String> = b.query.split_whitespace().map(lower).collect();
    let mut kept: Vec<usize> = (0..items.len())
        .filter(|&i| {
            let item = &items[i];
            if !b.r#type.is_empty() && item.r#type != b.r#type {
                return false;
            }
            if b.installable && install_verdict(item, build).is_err() {
                return false;
            }
            if words.is_empty() {
                return true;
            }
            let hay = lower(&format!("{} {} {}", item.name, item.maker, item.pods.join(" ")));
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect();
    let by_name = |a: &CatalogItem, b: &CatalogItem| lower(&a.name).cmp(&lower(&b.name)).then(a.id.cmp(&b.id));
    kept.sort_by(|&x, &y| {
        let (a, c) = (&items[x], &items[y]);
        match b.sort {
            Sort::Newest => c.date.cmp(&a.date).then(c.id.cmp(&a.id)),
            Sort::Downloads => c.downloads.cmp(&a.downloads).then_with(|| by_name(a, c)),
            Sort::Name => by_name(a, c),
            Sort::Maker => lower(&a.maker).cmp(&lower(&c.maker)).then_with(|| by_name(a, c)),
        }
    });
    kept
}

/// The catalog's types for one kind, most common first (`catalogTypes`).
pub fn catalog_types(items: &[CatalogItem]) -> Vec<String> {
    let mut n: Vec<(String, usize)> = Vec::new();
    for item in items.iter().filter(|i| !i.r#type.is_empty()) {
        match n.iter_mut().find(|(t, _)| *t == item.r#type) {
            Some(e) => e.1 += 1,
            None => n.push((item.r#type.clone(), 1)),
        }
    }
    n.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    n.into_iter().map(|(t, _)| t).collect()
}

/// mtm2.com's download counter, told of an install as CP4 tells it (OpenMTM2 CP4_EXE_ANALYSIS.md 22.2): a POST of
/// `count_body` (a form), after a fresh download has passed its SHA-256 check (`COUNT_URL`).
pub const COUNT_URL: &str = "https://mtm2.com/api/count.php";

/// An install id: 32 lowercase hex digits (16 random bytes), kept for good, as CP4 keeps it (`isInstallId`).
pub fn is_install_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// An install id from 16 random bytes.
pub fn install_id_of(bytes: [u8; 16]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The counter's form body for an install of `item`: `kind=&id=&sha256=&install=` (`countBody`). Every value is
/// letters and digits, so nothing needs escaping.
pub fn count_body(item: &CatalogItem, install_id: &str) -> String {
    let kind = item.kind.map_or("", Kind::as_str);
    format!("kind={kind}&id={}&sha256={}&install={install_id}", item.id, item.sha256.to_ascii_lowercase())
}

/// Whether a name is a POD or EPD archive (`isPodName`).
pub fn is_pod_name(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n.ends_with(".pod") || n.ends_with(".epd")
}

const EOCD: u32 = 0x0605_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const LOCAL: u32 = 0x0403_4b50;

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Every POD (or EPD) in the ZIP `bytes`, in its directory's order, named without its folders (`podsInZip`): stored or
/// deflated entries only; encrypted entries are skipped, ZIP64 archives refused; nothing else is inflated. The unpacked
/// total is capped at `MAX_UNPACKED`.
pub fn pods_in_zip(bytes: &[u8]) -> Result<Vec<Unpacked>, String> {
    let lowest = bytes.len().saturating_sub(22 + 0xffff);
    let end = (lowest..=bytes.len().saturating_sub(22)).rev().find(|&at| u32_at(bytes, at) == Some(EOCD)).ok_or("not a ZIP file")?;
    let damaged = || "a damaged ZIP directory".to_string();
    let count = u16_at(bytes, end + 10).ok_or_else(damaged)?;
    let size = u32_at(bytes, end + 12).ok_or_else(damaged)?;
    let start = u32_at(bytes, end + 16).ok_or_else(damaged)?;
    if start == u32::MAX || size == u32::MAX || count == 0xffff {
        return Err("a ZIP64 archive, which is not read".into());
    }
    let mut at = start as usize;
    let mut out = Vec::new();
    let mut total: u64 = 0;
    for _ in 0..count {
        if u32_at(bytes, at) != Some(CENTRAL) {
            return Err(damaged());
        }
        let flags = u16_at(bytes, at + 8).ok_or_else(damaged)?;
        let method = u16_at(bytes, at + 10).ok_or_else(damaged)?;
        let packed = u32_at(bytes, at + 20).ok_or_else(damaged)? as usize;
        let unpacked = u32_at(bytes, at + 24).ok_or_else(damaged)? as usize;
        let name_len = u16_at(bytes, at + 28).ok_or_else(damaged)?;
        let extra_len = u16_at(bytes, at + 30).ok_or_else(damaged)?;
        let comment_len = u16_at(bytes, at + 32).ok_or_else(damaged)?;
        let local = u32_at(bytes, at + 42).ok_or_else(damaged)? as usize;
        let raw = bytes.get(at + 46..at + 46 + name_len).ok_or_else(damaged)?;
        // UTF-8 when the entry says so (flag bit 11), else the old DOS code page read byte for byte.
        let full: String = if flags & 0x800 != 0 { String::from_utf8_lossy(raw).into_owned() } else { raw.iter().map(|&b| b as char).collect() };
        at += 46 + name_len + extra_len + comment_len;
        let name = full.replace('\\', "/").rsplit('/').next().unwrap_or("").to_string();
        if name.is_empty() || !is_pod_name(&name) || flags & 1 != 0 {
            continue;
        }
        if u32_at(bytes, local) != Some(LOCAL) {
            return Err(format!("a damaged ZIP entry, {name}"));
        }
        let data_at = local + 30 + u16_at(bytes, local + 26).unwrap_or(0) + u16_at(bytes, local + 28).unwrap_or(0);
        let data = bytes.get(data_at..data_at + packed).ok_or_else(|| format!("a damaged ZIP entry, {name}"))?;
        total += unpacked as u64;
        if total > MAX_UNPACKED {
            return Err("This download is too big to unpack (over 2 GB).".into());
        }
        match method {
            0 => out.push(Unpacked { name, bytes: data.to_vec() }),
            8 => {
                let bytes = inflate_raw(data, 0, Some(unpacked)).map_err(|e| format!("{name}: {e}"))?;
                out.push(Unpacked { name, bytes });
            }
            _ => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn raw(over: Value) -> Value {
        let mut base = json!({
            "id": 1, "kind": "track", "name": "Test Bowl", "maker": "Someone", "type": "Circuit", "date": "2001-02-03", "year": 2001,
            "dl": 10, "minbuild": 0, "size": 1000, "description": null, "format": "zip", "url": "https://mtm2.com/~tracks/T2001/bowl.zip",
            "page": "", "thumb": "", "pic": "", "sha256": SHA, "pods": ["BOWL.POD"], "m2mode": null, "m2hint": null
        });
        if let (Value::Object(b), Value::Object(o)) = (&mut base, over) {
            b.extend(o);
        }
        base
    }

    fn items(list: Vec<Value>) -> Vec<CatalogItem> {
        let doc = json!({ "schema": 1, "kind": "track", "generated": "g", "count": list.len(), "items": list });
        parse_catalog(&doc.to_string(), Kind::Track).unwrap().items
    }

    fn item(over: Value) -> CatalogItem {
        items(vec![raw(over)]).remove(0)
    }

    #[test]
    fn the_catalog_files_live_under_the_api() {
        assert_eq!(version_url(), "https://mtm2.com/api/catalog-version.json");
        assert_eq!(catalog_url(Kind::Track), "https://mtm2.com/api/catalog-tracks.json");
        assert_eq!(catalog_url(Kind::Truck), "https://mtm2.com/api/catalog-trucks.json");
    }

    #[test]
    fn the_version_file_gives_etags_and_refuses_a_newer_schema() {
        let v = parse_catalog_version(r#"{"schema":1,"generated":"g","tracks":{"etag":"t1","count":2,"bytes":3},"trucks":{"etag":"k1","count":4,"bytes":5}}"#).unwrap();
        assert_eq!(v.track, KindVersion { etag: "t1".into(), count: 2, bytes: 3 });
        assert_eq!(v.of(Kind::Truck).etag, "k1");
        assert!(parse_catalog_version(r#"{"schema":2,"tracks":{},"trucks":{}}"#).unwrap_err().contains("newer than this game"));
        assert!(parse_catalog_version(r#"{"schema":1,"tracks":{},"trucks":{}}"#).unwrap_err().contains("no etags"));
    }

    #[test]
    fn a_catalog_must_be_of_its_kind() {
        let doc = json!({ "schema": 1, "kind": "track", "items": [raw(json!({}))] }).to_string();
        assert_eq!(parse_catalog(&doc, Kind::Track).unwrap().items[0].name, "Test Bowl");
        assert!(parse_catalog(&doc, Kind::Truck).unwrap_err().contains("kind mismatch"));
        assert!(parse_catalog(r#"{"schema":1,"kind":"track"}"#, Kind::Track).unwrap_err().contains("no items array"));
    }

    #[test]
    fn zip_and_m2pod_install_rar_and_exe_do_not() {
        assert_eq!(install_verdict(&item(json!({})), SUPPORTED_MINBUILD), Ok(()));
        assert_eq!(install_verdict(&item(json!({"format": "m2pod"})), SUPPORTED_MINBUILD), Ok(()));
        assert!(install_verdict(&item(json!({"format": "rar"})), 3).unwrap_err().contains("open it on mtm2.com"));
        assert!(install_verdict(&item(json!({"minbuild": 5})), 4).unwrap_err().contains("newer version"));
        assert_eq!(install_verdict(&item(json!({"minbuild": 3})), SUPPORTED_MINBUILD), Ok(()));
        assert!(install_verdict(&item(json!({"size": null})), 3).unwrap_err().contains("size is unknown"));
        assert!(install_verdict(&item(json!({"pods": null})), 3).unwrap_err().contains("no .POD"));
        assert!(install_verdict(&item(json!({"pods": ["TRUCK.POD"]})), 3).unwrap_err().contains("game file"));
        assert!(install_verdict(&item(json!({"pods": ["a/b.POD"]})), 3).unwrap_err().contains("cannot be installed"));
    }

    #[test]
    fn pod_names_fit_for_pod_ini() {
        assert!(pod_name_ok("BOWL.POD") && pod_name_ok("bowl.pod") && pod_name_ok("Desert Rumble.pod"));
        assert!(!pod_name_ok(" A.POD") && !pod_name_ok("dir/BOWL.POD") && !pod_name_ok("BOWL.ZIP"));
        assert!(pod_name_ok(&format!("{}.POD", "A".repeat(75))) && !pod_name_ok(&format!("{}.POD", "A".repeat(76))));
    }

    #[test]
    fn a_download_is_matched_to_the_listed_pods() {
        let it = item(json!({"pods": ["Bowl.pod", "EXTRA.POD"]}));
        let f = |n: &str, b: &[u8]| Unpacked { name: n.into(), bytes: b.to_vec() };
        let (pods, missing) = match_download(&it, vec![f("folder/bowl.POD", &[1, 2]), f("readme.txt", &[1]), f("OTHER.POD", &[1])]).unwrap();
        assert_eq!(pods.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["BOWL.POD"]);
        assert_eq!(missing, ["EXTRA.POD"]);
        assert!(match_download(&it, vec![f("a/BOWL.POD", &[1]), f("b/BOWL.POD", &[3])]).unwrap_err().contains("two different copies"));
    }

    #[test]
    fn browse_filters_and_sorts() {
        let list = items(vec![
            raw(json!({"id": 1, "name": "Alpha Bowl", "maker": "Zed", "date": "2001-01-01", "dl": 5})),
            raw(json!({"id": 2, "name": "Beta Rally", "type": "Rally", "maker": "Amy", "date": "2005-01-01", "dl": 50, "pods": ["BETA.POD"]})),
            raw(json!({"id": 3, "name": "Gamma", "maker": "Bob", "date": "2003-01-01", "dl": 20, "format": "rar"})),
        ]);
        let ids = |b: Browse| browse(&list, &b, SUPPORTED_MINBUILD).into_iter().map(|i| list[i].id).collect::<Vec<_>>();
        assert_eq!(ids(Browse { sort: Sort::Newest, ..Default::default() }), [2, 3, 1]);
        assert_eq!(ids(Browse { sort: Sort::Downloads, ..Default::default() }), [2, 3, 1]);
        assert_eq!(ids(Browse { sort: Sort::Name, ..Default::default() }), [1, 2, 3]);
        assert_eq!(ids(Browse { sort: Sort::Maker, ..Default::default() }), [2, 3, 1]);
        assert_eq!(ids(Browse { query: "beta.pod".into(), ..Default::default() }), [2]);
        assert_eq!(ids(Browse { query: "bowl zed".into(), ..Default::default() }), [1]);
        assert_eq!(ids(Browse { r#type: "Rally".into(), ..Default::default() }), [2]);
        assert_eq!(ids(Browse { installable: true, sort: Sort::Name, ..Default::default() }), [1, 2]);
        assert_eq!(catalog_types(&list), ["Circuit", "Rally"]);
    }

    #[test]
    fn an_install_is_counted_by_kind_id_and_sha() {
        assert_eq!(COUNT_URL, "https://mtm2.com/api/count.php");
        let id = install_id_of([0xab; 16]);
        assert!(is_install_id(&id), "{id}");
        assert!(!is_install_id("1") && !is_install_id(&id.to_ascii_uppercase()));
        let up = item(json!({"id": 42, "sha256": SHA.to_ascii_uppercase()}));
        assert_eq!(count_body(&up, &id), format!("kind=track&id=42&sha256={SHA}&install={id}"));
    }

    /// A stored ZIP of two entries, written by hand: a POD in a folder and a readme.
    #[test]
    fn the_pods_of_a_zip_are_read() {
        let mut zip = Vec::new();
        let mut central = Vec::new();
        for (name, data) in [("tracks/BOWL.POD", &b"POD1data"[..]), ("readme.txt", &b"hi"[..])] {
            let local = zip.len() as u32;
            zip.extend(LOCAL.to_le_bytes());
            zip.extend([20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            zip.extend((data.len() as u32).to_le_bytes());
            zip.extend((data.len() as u32).to_le_bytes());
            zip.extend((name.len() as u16).to_le_bytes());
            zip.extend(0u16.to_le_bytes());
            zip.extend(name.as_bytes());
            zip.extend(data);
            central.extend(CENTRAL.to_le_bytes());
            central.extend([20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            central.extend((data.len() as u32).to_le_bytes());
            central.extend((data.len() as u32).to_le_bytes());
            central.extend((name.len() as u16).to_le_bytes());
            central.extend([0u8; 12]);
            central.extend(local.to_le_bytes());
            central.extend(name.as_bytes());
        }
        let at = zip.len() as u32;
        zip.extend(&central);
        zip.extend(EOCD.to_le_bytes());
        zip.extend([0, 0, 0, 0, 2, 0, 2, 0]);
        zip.extend((central.len() as u32).to_le_bytes());
        zip.extend(at.to_le_bytes());
        zip.extend([0, 0]);
        let pods = pods_in_zip(&zip).unwrap();
        assert_eq!(pods, vec![Unpacked { name: "BOWL.POD".into(), bytes: b"POD1data".to_vec() }]);
        assert!(pods_in_zip(b"not a zip at all, sorry").is_err());
    }
}
