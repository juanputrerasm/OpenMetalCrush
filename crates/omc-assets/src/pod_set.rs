//! The game's file system: PODs mounted in `POD.INI` order. Ports OpenMTM2 `src/worker/pods.js`.
//!
//! A path is upper-cased and looked up in every mount, in lookup order; the first match wins. Each mount has a
//! family ("MTM", "CPR", "EVO1", "EVO2", "TV", "HB" or ""), and a view looks through its own family's mounts
//! first, then the rest, so another game's archive never shadows an MTM2 file of the same name.
//! `prefer_game` puts one game's archives first within that order, `prefer_mount` one archive before all.

use openphotex::pod::{normalize_pod_path, PodArchive, PodEntry};
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, OnceLock};

/// The family a view looks through first when none is named. `DEFAULT_FAMILY`.
pub const DEFAULT_FAMILY: &str = "MTM";

/// The lookup family of a detected game: MTM1 and MTM2 share their archives. `gameFamily`.
pub fn game_family(game: Option<&str>) -> &str {
    match game {
        Some("MTM1") | Some("MTM2") => "MTM",
        Some(g) => g,
        None => "",
    }
}

/// Where a mount's payloads are read from.
pub trait EntrySource: Send + Sync {
    fn read(&self, entry: &PodEntry) -> io::Result<Vec<u8>>;
    /// The whole archive's bytes, a piece at a time (the network's track checksum over the POD, asset-worker.js
    /// `trackChecksum`). Unsupported unless the source says otherwise.
    fn for_each_chunk(&self, _f: &mut dyn FnMut(&[u8])) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "the archive's bytes are not at hand"))
    }
}

/// An archive held in memory (tests, small add-ons).
pub struct BytesSource(pub Vec<u8>);

impl EntrySource for BytesSource {
    fn read(&self, entry: &PodEntry) -> io::Result<Vec<u8>> {
        openphotex::pod::read_pod_entry(&self.0, entry.offset, entry.length)
            .map(<[u8]>::to_vec)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
    fn for_each_chunk(&self, f: &mut dyn FnMut(&[u8])) -> io::Result<()> {
        f(&self.0);
        Ok(())
    }
}

/// One mounted archive.
pub struct Mount {
    pub name: String,
    pub archive: PodArchive,
    pub family: Option<String>,
    pub game: Option<String>,
    pub source: Box<dyn EntrySource>,
}

impl Mount {
    fn family(&self) -> &str {
        self.family.as_deref().unwrap_or(DEFAULT_FAMILY)
    }
}

struct Table {
    mount: Mount,
    /// The first entry of each path, by normalized name.
    by_path: HashMap<String, usize>,
    /// The same, in directory order (JS Map insertion order), for `list`.
    in_order: Vec<usize>,
}

/// A view of the mounts. Cheap to clone; every view shares the same mounts.
#[derive(Clone)]
pub struct PodSet {
    tables: Arc<Vec<Table>>,
    /// Indexes into `tables`, in this view's lookup order.
    order: Arc<Vec<usize>>,
    family: String,
    game: Option<String>,
    first: Option<String>,
    /// Every visible entry once, in lookup order (`palette-resolver.js` `mergedArchive`), made when first asked for.
    merged: Arc<OnceLock<PodArchive>>,
}

/// A path found: the mount that wins it and its entry there.
pub struct Hit<'a> {
    pub mount: &'a Mount,
    pub entry: &'a PodEntry,
    /// The normalized path.
    pub path: String,
}

impl PodSet {
    /// `createVfs(mounts)`: the view for the default family.
    pub fn new(mounts: Vec<Mount>) -> Self {
        let tables = mounts
            .into_iter()
            .map(|mount| {
                let (mut by_path, mut in_order) = (HashMap::new(), Vec::new());
                for (i, entry) in mount.archive.entries.iter().enumerate() {
                    if !by_path.contains_key(&entry.normalized_name) {
                        by_path.insert(entry.normalized_name.clone(), i);
                        in_order.push(i);
                    }
                }
                Table { mount, by_path, in_order }
            })
            .collect();
        Self::view(Arc::new(tables), DEFAULT_FAMILY.into(), None, None)
    }

    fn view(tables: Arc<Vec<Table>>, family: String, game: Option<String>, first: Option<String>) -> Self {
        let all: Vec<usize> = (0..tables.len()).collect();
        let split = |list: Vec<usize>, keep: &dyn Fn(&Table) -> bool| -> Vec<usize> {
            let (a, b): (Vec<usize>, Vec<usize>) = list.into_iter().partition(|&i| keep(&tables[i]));
            a.into_iter().chain(b).collect()
        };
        let mut order = split(all, &|t| t.mount.family() == family);
        if let Some(g) = &game {
            order = split(order, &|t| t.mount.game.as_deref() == Some(g));
        }
        if let Some(f) = &first {
            order = split(order, &|t| &t.mount.name == f);
        }
        Self { tables, order: Arc::new(order), family, game, first, merged: Arc::new(OnceLock::new()) }
    }

    /// The view's entries as one archive: each visible path once, the entry of the mount that wins it, in lookup
    /// order then directory order. OpenPhotex's palette ranking takes one archive (worker/palette-resolver.js
    /// `mergedArchive`); its entries are read back by path through the view.
    pub fn merged_archive(&self) -> &PodArchive {
        self.merged.get_or_init(|| {
            let mut seen = std::collections::HashSet::new();
            let mut entries = Vec::new();
            for &i in self.order.iter() {
                let t = &self.tables[i];
                for entry in &t.mount.archive.entries {
                    if seen.insert(entry.normalized_name.as_str()) {
                        entries.push(entry.clone());
                    }
                }
            }
            PodArchive {
                format: self.tables.first().map_or(openphotex::pod::PodFormat::Pod1, |t| t.mount.archive.format),
                comment: String::new(),
                entries,
                byte_length: 0,
                directory_offset: 0,
                directory_end: 0,
                checksum: None,
                audit_count: None,
            }
        })
    }

    pub fn family(&self) -> &str {
        &self.family
    }

    /// The mounts in this view's lookup order.
    pub fn mounts(&self) -> impl Iterator<Item = &Mount> {
        self.order.iter().map(|&i| &self.tables[i].mount)
    }

    /// The mounts in the order the player set.
    pub fn all_mounts(&self) -> impl Iterator<Item = &Mount> {
        self.tables.iter().map(|t| &t.mount)
    }

    /// The same mounts looked up for another family's track. `scoped`.
    pub fn scoped(&self, family: &str) -> Self {
        Self::view(self.tables.clone(), family.into(), None, None)
    }

    /// The same view with one game's archives (`Mount::game`) first. `preferGame`.
    pub fn prefer_game(&self, game: &str) -> Self {
        Self::view(self.tables.clone(), self.family.clone(), Some(game.into()), self.first.clone())
    }

    /// The same view with one archive (by `Mount::name`) first. `preferMount`.
    pub fn prefer_mount(&self, name: &str) -> Self {
        Self::view(self.tables.clone(), self.family.clone(), self.game.clone(), Some(name.into()))
    }

    /// The mount and entry that win `path`.
    pub fn find(&self, path: &str) -> Option<Hit<'_>> {
        let key = normalize_pod_path(path);
        self.order.iter().find_map(|&i| {
            let t = &self.tables[i];
            t.by_path.get(&key).map(|&e| Hit { mount: &t.mount, entry: &t.mount.archive.entries[e], path: key.clone() })
        })
    }

    /// Every mounted occurrence of a single path, in normal lookup order.
    /// Sound resolution may pick another source when a sample is missing or bad.
    pub fn find_all(&self, path: &str) -> Vec<Hit<'_>> {
        let key = normalize_pod_path(path);
        self.order.iter().filter_map(|&i| {
            let t = &self.tables[i];
            t.by_path.get(&key).map(|&e| Hit { mount: &t.mount, entry: &t.mount.archive.entries[e], path: key.clone() })
        }).collect()
    }

    /// The bytes of `path`, `None` when no mount has it.
    pub fn read(&self, path: &str) -> io::Result<Option<Vec<u8>>> {
        match self.find(path) {
            Some(hit) => hit.mount.source.read(hit.entry).map(Some),
            None => Ok(None),
        }
    }

    /// Every visible path ending with one of `extensions`, each once, resolved to the mount that wins it, in
    /// lookup order then directory order.
    pub fn list(&self, extensions: &[&str]) -> Vec<Hit<'_>> {
        let exts: Vec<String> = extensions.iter().map(|e| e.to_uppercase()).collect();
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for &i in self.order.iter() {
            let t = &self.tables[i];
            for &e in &t.in_order {
                let entry = &t.mount.archive.entries[e];
                let path = &entry.normalized_name;
                if !exts.iter().any(|x| path.ends_with(x.as_str())) || !seen.insert(path.clone()) {
                    continue;
                }
                out.push(Hit { mount: &t.mount, entry, path: path.clone() });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openphotex::pod::{parse_pod, write_pod1, Pod1Entry};

    fn mount(name: &str, family: Option<&str>, entries: &[(&str, &str)]) -> Mount {
        let list: Vec<_> = entries.iter().map(|(n, d)| Pod1Entry { name: n, data: d.as_bytes(), palette_name: None }).collect();
        let bytes = write_pod1(name, &list).unwrap();
        Mount {
            name: name.into(),
            archive: parse_pod(&bytes).unwrap(),
            family: family.map(Into::into),
            game: None,
            source: Box::new(BytesSource(bytes)),
        }
    }

    fn text(v: io::Result<Option<Vec<u8>>>) -> Option<String> {
        v.unwrap().map(|b| String::from_utf8(b).unwrap())
    }

    // OpenMTM2 tests/vfs-catalog.test.mjs, "the first mounted POD wins a path, lookups ignore case and slash style".
    #[test]
    fn the_first_mounted_pod_wins_a_path() {
        let pods = PodSet::new(vec![
            mount("FIRST.POD", None, &[("ART\\A.RAW", "first")]),
            mount("SECOND.POD", None, &[("ART\\A.RAW", "second"), ("ART\\B.RAW", "only in second")]),
        ]);
        assert_eq!(text(pods.read("art/a.raw")).as_deref(), Some("first"));
        assert_eq!(text(pods.read("ART\\B.RAW")).as_deref(), Some("only in second"));
        assert_eq!(pods.find("ART/A.RAW").unwrap().mount.name, "FIRST.POD");
        assert_eq!(text(pods.read("ART/MISSING.RAW")), None);
        let listed: Vec<String> = pods.list(&[".raw"]).iter().map(|h| format!("{}@{}", h.path, h.mount.name)).collect();
        assert_eq!(listed, ["ART/A.RAW@FIRST.POD", "ART/B.RAW@SECOND.POD"]);
    }

    #[test]
    fn another_family_never_shadows_the_view_family() {
        let pods = PodSet::new(vec![
            mount("CPR.POD", Some("CPR"), &[("ART\\A.RAW", "cpr")]),
            mount("MTM.POD", None, &[("ART\\A.RAW", "mtm")]),
        ]);
        assert_eq!(text(pods.read("ART/A.RAW")).as_deref(), Some("mtm"));
        assert_eq!(text(pods.scoped("CPR").read("ART/A.RAW")).as_deref(), Some("cpr"));
        assert_eq!(text(pods.prefer_mount("CPR.POD").read("ART/A.RAW")).as_deref(), Some("cpr"));
    }
}
