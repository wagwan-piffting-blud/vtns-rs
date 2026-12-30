//! Every voice install under a set of folders: what the GUI lists, what the
//! CLI's `--voice` can name and what `--ttsvoice` offers the system front
//! ends. An install holds `data-common` and a `data-<voice>` per voice.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use crate::lang::Lang;

#[derive(Clone, Debug)]
pub struct Voice {
    /// `paul`, `kate`, `julie`, `james` or `violeta`.
    pub key: &'static str,
    /// `Paul`, `Kate`, ...: the voice alone, without its build.
    pub name: &'static str,
    pub lang: Lang,
    /// "2014", "2009" or "2004": which engine build the data selects.
    pub era: &'static str,
    /// The install the voice was found in.
    pub root: PathBuf,
    /// The `data-<dir>` folder name the engine opens.
    pub dir: String,
    /// `Paul`, `Paul (2009)`; with the install's folder name after it when
    /// another install has the same voice and build.
    pub label: String,
    /// `paul-2014`, `julie-2009`; a second install of the same voice and
    /// build adds a hash of its path, so an id stays with its folder.
    pub id: String,
}

/// Where voices are looked for when no folder is given: $VTPAUL_DATA, the
/// folder holding the program, then this platform's default folders
/// (`crate::install`).
pub fn default_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(r) = std::env::var_os("VTPAUL_DATA").filter(|v| !v.is_empty()) {
        roots.push(r.into());
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        roots.push(dir);
    }
    roots.extend(crate::install::default_roots());
    roots
}

/// The index version the bank's first pool carries ("ver.2013", ...).
fn bank_version(m16: &Path) -> Option<String> {
    let list = std::fs::read_to_string(m16.join("dblist.idx")).ok()?;
    let first = list.split_whitespace().nth(1)?;
    let mut head = [0u8; 9];
    let mut f = std::fs::File::open(m16.join("mc_idx_tbl").join(first)).ok()?;
    f.read_exact(&mut head).ok()?;
    Some(String::from_utf8_lossy(&head[1..]).into_owned())
}

fn rank(key: &str) -> usize {
    ["paul", "kate", "julie", "james", "violeta"].iter().position(|k| *k == key).unwrap_or(usize::MAX)
}

fn voice_of(root: &Path, dir: &str) -> Option<Voice> {
    let (key, name, lang) = match dir.to_ascii_lowercase().as_str() {
        "paul" => ("paul", "Paul", Lang::Eng),
        "kate" => ("kate", "Kate", Lang::Eng),
        "juli" | "julie" => ("julie", "Julie", Lang::Eng),
        "jame" | "james" => ("james", "James", Lang::Eng),
        "violeta" => ("violeta", "Violeta", Lang::Spa),
        _ => return None,
    };
    let m16 = root.join(format!("data-{dir}")).join("M16");
    let ver = bank_version(&m16)?;
    let era = match ver.as_str() {
        "ver.2013" => "2014",
        "ver.2004" if lang == Lang::Eng => "2004",
        _ => "2009",
    };
    let label = if era == "2014" { name.to_string() } else { format!("{name} ({era})") };
    Some(Voice { key, name, lang, era, root: root.to_path_buf(), dir: dir.to_string(), label, id: format!("{key}-{era}") })
}

fn subdirs(p: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(p) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_dir()).collect();
    v.sort();
    v
}

/// The installs in `root` and up to two folders below it.
fn installs(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut walk = vec![(root.to_path_buf(), 0)];
    while let Some((p, depth)) = walk.pop() {
        if p.join("data-common").is_dir() {
            found.push(p.clone());
        }
        if depth < 2 {
            // reversed, so the stack hands them out in name order
            walk.extend(subdirs(&p).into_iter().rev().map(|c| (c, depth + 1)));
        }
    }
    found
}

/// `p` made absolute, with `.` and `..` taken out by name alone: `source`
/// and the ids' hashes should not change with how a folder was spelled.
fn tidy(p: &Path) -> PathBuf {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

fn fnv1a32(b: &[u8]) -> u32 {
    b.iter().fold(0x811c9dc5u32, |h, &x| (h ^ x as u32).wrapping_mul(0x01000193))
}

/// Every voice under `root`.
pub fn scan(root: &Path) -> Vec<Voice> {
    find(&[root.to_path_buf()])
}

/// Every voice under `roots`, each install once: Paul, Kate, Julie, James,
/// Violeta, the newest build of each first. Installs of the same voice and
/// build keep the order they were found in, the earlier root first.
pub fn find(roots: &[PathBuf]) -> Vec<Voice> {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut found: Vec<Voice> = Vec::new();
    for r in roots {
        for inst in installs(&tidy(r)) {
            if !seen.insert(std::fs::canonicalize(&inst).unwrap_or_else(|_| inst.clone())) {
                continue;
            }
            for d in subdirs(&inst) {
                let Some(dir) = d.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("data-")) else { continue };
                if let Some(v) = voice_of(&inst, dir) {
                    found.push(v);
                }
            }
        }
    }
    found.sort_by_key(|v| (rank(v.key), Reverse(v.era)));

    let same = |a: &Voice, b: &Voice| a.key == b.key && a.era == b.era;
    for i in 0..found.len() {
        if found.iter().enumerate().any(|(j, f)| j != i && same(f, &found[i])) {
            let folder = found[i].root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            found[i].label = format!("{} — {folder}", found[i].label);
        }
        if found[..i].iter().any(|f| same(f, &found[i])) {
            let h = fnv1a32(found[i].root.to_string_lossy().as_bytes());
            found[i].id = format!("{}-{h:08x}", found[i].id);
        }
    }
    // two installs of one voice in folders of the same name
    let labels: Vec<String> = found.iter().map(|f| f.label.clone()).collect();
    for (i, f) in found.iter_mut().enumerate() {
        let n = labels[..i].iter().filter(|l| **l == labels[i]).count();
        if n > 0 {
            f.label = format!("{} {}", labels[i], n + 1);
        }
    }
    found
}
