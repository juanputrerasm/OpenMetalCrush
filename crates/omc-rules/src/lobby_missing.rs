//! What a network game uses and this install lacks, and which mtm2.com item brings it: Community Patch 4 beta 0.56's
//! lobby panel "You don't have:". Ports OpenMTM2 `src/game/lobby-missing.js` (docs/CP4_056_FEATURES.md 8.3 there).
//! Pure: `openmetalcrush::lobby_missing` does the asking.

use crate::pod_catalog::{install_verdict, Catalog, CatalogItem, Kind, SUPPORTED_MINBUILD};
use crate::truck_files::{is_tr2_file, trk_twin, truck_stem};

/// A file a network game uses that is not installed here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub kind: Kind,
    /// `BOWL.SIT` or `SNAKE.TRK`, upper case.
    pub file: String,
    pub name: String,
    /// The host's checksum of the track's archive, once it has said it.
    pub crc: Option<u32>,
    /// Who drives the truck.
    pub who: Vec<String>,
}

/// A player as the lobby knows them, for `missing_content`.
pub struct Seat<'a> {
    pub name: &'a str,
    pub truck: &'a str,
    pub local: bool,
    pub computer: bool,
}

/// The track first (`(sit, name, the host's checksum)`), then the other people's trucks, each once
/// (`missingContent`). A computer truck is not among them: its driver's machine picks it for the race.
pub fn missing_content(track: Option<(&str, &str, Option<u32>)>, players: &[Seat], has_track: &dyn Fn(&str) -> bool, has_truck: &dyn Fn(&str) -> bool) -> Vec<Missing> {
    let mut out: Vec<Missing> = Vec::new();
    if let Some((sit, name, crc)) = track.filter(|(sit, ..)| !sit.is_empty() && !has_track(sit)) {
        out.push(Missing { kind: Kind::Track, file: sit.trim().to_uppercase(), name: if name.is_empty() { sit } else { name }.into(), crc, who: Vec::new() });
    }
    for p in players.iter().filter(|p| !p.local && !p.computer && !p.truck.is_empty() && !has_truck(p.truck)) {
        let file = p.truck.trim().to_uppercase();
        match out.iter_mut().find(|m| m.kind == Kind::Truck && m.file == file) {
            Some(m) => m.who.push(p.name.into()),
            None => out.push(Missing { kind: Kind::Truck, name: truck_stem(&file).into(), file, crc: None, who: vec![p.name.into()] }),
        }
    }
    out
}

/// Whether a catalog says which files its items hold (`listsFiles`); one kept from before mtm2.com listed them does not.
pub fn lists_files(catalog: &Catalog) -> bool {
    catalog.items.iter().any(|i| !i.files.is_empty())
}

/// An item that brings a missing file, and whether it can be installed here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Found<'a> {
    pub item: &'a CatalogItem,
    pub installable: bool,
}

/// The best item of one catalog that holds `file`: one the game can install, then the host's very archive, then the newest.
fn best_item<'a>(catalog: Option<&'a Catalog>, file: &str, crc: Option<u32>) -> Option<Found<'a>> {
    let order = |i: &'a CatalogItem| (install_verdict(i, SUPPORTED_MINBUILD).is_ok(), crc.is_some_and(|c| i.podcrc.contains(&Some(c))), i.date.as_str(), i.id);
    let item = catalog?.items.iter().filter(|i| i.files.iter().any(|f| f == file)).max_by(|a, b| order(a).cmp(&order(b)))?;
    Some(Found { item, installable: order(item).0 })
}

/// `best_item` over both kinds, the file's own first: the other one's (a track's POD may hold a truck) only when it
/// alone can be installed.
fn best_of_kinds<'a>(kind: Kind, file: &str, crc: Option<u32>, catalogs: &dyn Fn(Kind) -> Option<&'a Catalog>) -> Option<Found<'a>> {
    let own = best_item(catalogs(kind), file, crc);
    if own.is_some_and(|f| f.installable) {
        return own;
    }
    let other = best_item(catalogs(other_kind(kind)), file, crc);
    if other.is_some_and(|o| own.is_none() || o.installable) { other } else { own }
}

pub fn other_kind(kind: Kind) -> Kind {
    match kind {
        Kind::Track => Kind::Truck,
        Kind::Truck => Kind::Track,
    }
}

/// The mtm2.com item that brings a missing file, as CP4 picks it (`findItem`). A `.TR2` truck not found as such is
/// looked for as its `.TRK`, which races as the same truck.
pub fn find_item<'a>(missing: &Missing, catalogs: &dyn Fn(Kind) -> Option<&'a Catalog>) -> Option<Found<'a>> {
    let found = best_of_kinds(missing.kind, &missing.file, missing.crc, catalogs);
    if found.is_some_and(|f| f.installable) || !is_tr2_file(&missing.file) {
        return found;
    }
    let twin = best_of_kinds(missing.kind, &trk_twin(&missing.file), None, catalogs);
    if twin.is_some_and(|t| found.is_none() || t.installable) { twin } else { found }
}

/// Whether the item may be another version than the host's (`mayDiffer`): its archives' checksums are all known, and
/// none is the host's.
pub fn may_differ(missing: &Missing, item: &CatalogItem) -> bool {
    let Some(crc) = missing.crc.filter(|_| missing.kind == Kind::Track) else { return false };
    !item.podcrc.is_empty() && item.podcrc.len() >= item.pods.len() && item.podcrc.iter().all(|c| c.is_some_and(|c| c != crc))
}

/// The first of the item's PODs whose name an archive already here has (`nameTaken`): installing it would replace that
/// one. `here`: names or paths.
pub fn name_taken<'a>(item: &'a CatalogItem, here: &[String]) -> Option<&'a str> {
    let base = |p: &str| p.rsplit(['/', '\\']).next().unwrap_or("").to_uppercase();
    item.pods.iter().find(|pod| here.iter().any(|h| base(h) == pod.to_uppercase())).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pod_catalog::parse_catalog;
    use serde_json::{json, Value};

    fn item(id: i64, over: Value) -> Value {
        let mut v = json!({ "id": id, "name": format!("Item {id}"), "date": "2001-01-01", "minbuild": 0, "size": 1000, "format": "zip",
            "url": "https://mtm2.com/x.zip", "sha256": "a".repeat(64), "pods": [format!("P{id}.POD")], "files": ["WORLD\\Bowl.sit"], "podcrc": [id] });
        v.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
        v
    }
    fn catalog(kind: Kind, items: Vec<Value>) -> Catalog {
        parse_catalog(&json!({ "schema": 1, "kind": kind.as_str(), "items": items }).to_string(), kind).unwrap()
    }
    fn bowl(crc: Option<u32>) -> Missing {
        Missing { kind: Kind::Track, file: "BOWL.SIT".into(), name: "Bowl".into(), crc, who: Vec::new() }
    }

    #[test]
    fn an_items_files_are_bare_upper_case_names() {
        let c = catalog(Kind::Track, vec![item(1, json!({ "podcrc": [5, null, -1, 4294967295u32] }))]);
        assert_eq!(c.items[0].files, ["BOWL.SIT"]);
        assert_eq!(c.items[0].podcrc, [Some(5), None, None, Some(u32::MAX)]);
        assert!(lists_files(&c));
        assert!(!lists_files(&catalog(Kind::Track, vec![item(1, json!({ "files": null }))])));
    }

    #[test]
    fn the_track_then_each_other_persons_truck_once() {
        let seat = |name, truck, local, computer| Seat { name, truck, local, computer };
        let players = [seat("P1", "MINE.TRK", true, false), seat("P2", "SNAKE.TRK", false, false), seat("P3", "snake.trk", false, false), seat("P4", "CPU.TRK", false, true), seat("P5", "BIGFOOT.TRK", false, false)];
        let got = missing_content(Some(("bowl.sit", "The Bowl", Some(77))), &players, &|_| false, &|f| f == "BIGFOOT.TRK");
        assert_eq!(got, [
            Missing { kind: Kind::Track, file: "BOWL.SIT".into(), name: "The Bowl".into(), crc: Some(77), who: vec![] },
            Missing { kind: Kind::Truck, file: "SNAKE.TRK".into(), name: "SNAKE".into(), crc: None, who: vec!["P2".into(), "P3".into()] },
        ]);
        assert!(missing_content(Some(("bowl.sit", "", None)), &players, &|_| true, &|_| true).is_empty());
    }

    #[test]
    fn one_that_installs_then_the_hosts_archive_then_the_newest() {
        let pick = |crc, items| {
            let c = catalog(Kind::Track, items);
            find_item(&bowl(crc), &|k| (k == Kind::Track).then_some(&c)).map(|f| f.item.id)
        };
        assert_eq!(pick(None, vec![item(1, json!({})), item(2, json!({ "files": ["OTHER.SIT"] }))]), Some(1));
        assert_eq!(pick(None, vec![item(2, json!({ "files": [] }))]), None);
        assert_eq!(pick(None, vec![item(1, json!({ "date": "2003-01-01" })), item(2, json!({}))]), Some(1));
        assert_eq!(pick(None, vec![item(1, json!({})), item(2, json!({}))]), Some(2));
        assert_eq!(pick(Some(1), vec![item(1, json!({})), item(2, json!({ "date": "2009-01-01" }))]), Some(1));
        assert_eq!(pick(Some(1), vec![item(1, json!({ "format": "rar" })), item(2, json!({}))]), Some(2));
    }

    #[test]
    fn the_other_kind_only_when_it_alone_installs_and_a_tr2_by_its_trk() {
        let rar = catalog(Kind::Track, vec![item(1, json!({ "format": "rar" }))]);
        let zip = catalog(Kind::Track, vec![item(1, json!({}))]);
        let truck = catalog(Kind::Truck, vec![item(9, json!({}))]);
        assert_eq!(find_item(&bowl(None), &|k| Some(if k == Kind::Track { &rar } else { &truck })).unwrap().item.id, 9);
        assert_eq!(find_item(&bowl(None), &|k| Some(if k == Kind::Track { &zip } else { &truck })).unwrap().item.id, 1);
        assert!(!find_item(&bowl(None), &|k| (k == Kind::Track).then_some(&rar)).unwrap().installable);
        let trk = catalog(Kind::Truck, vec![item(3, json!({ "files": ["TANK.TRK"] }))]);
        let tr2 = catalog(Kind::Truck, vec![item(3, json!({ "files": ["TANK.TR2"] }))]);
        let tank = |file: &str| Missing { kind: Kind::Truck, file: file.into(), name: "TANK".into(), crc: None, who: vec![] };
        assert!(find_item(&tank("TANK.TR2"), &|k| (k == Kind::Truck).then_some(&trk)).is_some());
        assert!(find_item(&tank("TANK.TRK"), &|k| (k == Kind::Truck).then_some(&tr2)).is_none());
    }

    #[test]
    fn a_different_version_only_when_every_checksum_is_known() {
        let of = |podcrc: Value, crc, pods: Value| may_differ(&bowl(crc), &catalog(Kind::Track, vec![item(1, json!({ "podcrc": podcrc, "pods": pods }))]).items[0]);
        assert!(of(json!([5]), Some(6), json!(["A.POD"])));
        assert!(!of(json!([6]), Some(6), json!(["A.POD"])));
        assert!(!of(json!([5]), None, json!(["A.POD"])));
        assert!(!of(json!([5, null]), Some(6), json!(["A.POD", "B.POD"])));
        assert!(!of(json!([5]), Some(6), json!(["A.POD", "B.POD"])));
    }

    #[test]
    fn a_pod_name_already_here_is_not_replaced() {
        let c = catalog(Kind::Track, vec![item(1, json!({ "pods": ["Bowl.pod"] }))]);
        assert_eq!(name_taken(&c.items[0], &["GAME.POD".into(), "NewDownloads/BOWL.POD".into()]), Some("Bowl.pod"));
        assert_eq!(name_taken(&c.items[0], &["GAME.POD".into()]), None);
    }
}
