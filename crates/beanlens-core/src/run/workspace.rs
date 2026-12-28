//! Eclipse 작업 공간. 프로젝트와 다른 폴더에 있을 수 있어 흔히 두는 자리와 Eclipse의 기록에서 찾는다.

use super::{read_small, xml};
use crate::keymap;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const PREFS: &str = ".metadata/.plugins/org.eclipse.core.runtime/.settings";

/// 작업 공간에 등록된 자바
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jre {
    pub name: String,
    pub home: PathBuf,
    pub default: bool,
}

/// 이 프로젝트들을 연 적이 있는 작업 공간. 여럿이면 가장 최근 것
pub fn of_projects(dirs: &BTreeSet<PathBuf>, root: &Path) -> Option<PathBuf> {
    if let Some(w) = root.ancestors().take(5).find(|a| a.join(".metadata").is_dir()) {
        return Some(w.to_path_buf());
    }
    all(root).into_iter().find(|w| {
        locations(w).iter().any(|l| {
            let l = crate::project::canonical(l).unwrap_or_else(|_| l.clone());
            dirs.contains(&l) || l == root
        })
    })
}

/// 이 컴퓨터의 작업 공간. 최근에 쓴 것부터
pub fn all(root: &Path) -> Vec<PathBuf> {
    let home = PathBuf::from(super::intellij::home());
    let mut v: Vec<PathBuf> = root.ancestors().take(5).map(Path::to_path_buf).collect();
    for d in [Some(home.clone()), Some(home.join("Documents")), root.parent().map(Path::to_path_buf)] {
        let like = |p: &PathBuf| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            n.contains("workspace") || n.contains("eclipse") || n.starts_with("ws")
        };
        v.extend(d.iter().flat_map(|d| super::jdk::dirs(d)).filter(like));
    }
    // 설치 프로그램이 남긴 기록
    let log = home.join(".eclipse/org.eclipse.oomph.setup/setups/locations.setup");
    v.extend(read_small(&log).iter().flat_map(|t| recorded(t)));
    for e in installs(&home) {
        let f = e.join("configuration/.settings/org.eclipse.ui.ide.prefs");
        let t = read_small(&f).unwrap_or_default();
        let recent = t.lines().find_map(|l| l.strip_prefix("RECENT_WORKSPACES=")).map(keymap::unescape);
        v.extend(recent.iter().flat_map(|r| r.lines()).map(|l| PathBuf::from(l.trim())));
    }
    let used = |p: &PathBuf| {
        let f = p.join(PREFS);
        std::fs::metadata(f).and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::UNIX_EPOCH)
    };
    let mut seen = BTreeSet::new();
    v.retain(|p| p.join(".metadata").is_dir() && seen.insert(p.clone()));
    v.sort_by_key(|p| std::cmp::Reverse(used(p)));
    v
}

/// Eclipse와 STS를 흔히 풀어 두는 자리
fn installs(home: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut places: Vec<PathBuf> = vec![home.to_path_buf(), home.join("eclipse")];
    if cfg!(windows) {
        places.extend(["C:\\", "D:\\", "C:\\Program Files", "C:\\dev", "D:\\dev"].map(PathBuf::from));
    } else {
        places.extend(["/opt", "/Applications"].map(PathBuf::from));
    }
    for d in places.iter().flat_map(|p| super::jdk::dirs(p)) {
        let n = d.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !["eclipse", "sts", "spring-tool", "springtool", "java-", "jee-"].iter().any(|k| n.starts_with(k)) {
            continue;
        }
        out.extend([d.clone(), d.join("eclipse"), d.join("Contents/Eclipse")]);
    }
    out.retain(|d| d.join("configuration").is_dir());
    out
}

/// `file:/C:/Users/a/eclipse-workspace/.metadata/.plugins/…`에서 작업 공간을 꺼낸다.
fn recorded(t: &str) -> Vec<PathBuf> {
    t.split("file:").skip(1).filter_map(|p| Some(from_uri(p.split_once("/.metadata/")?.0))).collect()
}

/// `/C:/a%20b` → `C:/a b`
fn from_uri(p: &str) -> PathBuf {
    let b = p.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| p.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    let s = String::from_utf8_lossy(&out).into_owned();
    let s = s.replacen("///", "/", 1);
    match s.strip_prefix('/') {
        Some(r) if r.as_bytes().get(1) == Some(&b':') => r.into(),
        _ => s.into(),
    }
}

/// 이 작업 공간에 가져온, 다른 폴더에 있는 프로젝트들
fn locations(ws: &Path) -> Vec<PathBuf> {
    let d = ws.join(".metadata/.plugins/org.eclipse.core.resources/.projects");
    super::jdk::dirs(&d)
        .iter()
        .filter_map(|p| {
            let b = std::fs::read(p.join(".location")).ok().filter(|b| b.len() < 1 << 20)?;
            let s = String::from_utf8_lossy(&b);
            let a = s.find("URI//file:")? + "URI//file:".len();
            Some(from_uri(s[a..].split(|c: char| c.is_control()).next()?))
        })
        .collect()
}

/// 작업 공간의 설정 한 줄
pub fn pref(ws: &Path, plugin: &str, key: &str) -> Option<String> {
    let t = read_small(&ws.join(PREFS).join(format!("{plugin}.prefs")))?;
    let v = t.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='))?;
    Some(keymap::unescape(v)).filter(|v| !v.trim().is_empty())
}

pub fn jres(ws: &Path) -> Vec<Jre> {
    let x = pref(ws, "org.eclipse.jdt.launching", "org.eclipse.jdt.launching.PREF_VM_XML");
    let Some(x) = x.as_deref().and_then(xml::parse) else { return vec![] };
    // `57,org.eclipse.jdt.internal.debug.ui.launcher.StandardVMType13,1525329393523`
    let chosen = x.attr("defaultVM").and_then(|d| d.rsplit(',').next()).unwrap_or("").to_string();
    x.all("vmType")
        .flat_map(|t| t.all("vm"))
        .filter_map(|v| {
            Some(Jre {
                name: v.attr("name")?.to_string(),
                home: PathBuf::from(v.attr("path")?),
                default: v.attr("id") == Some(chosen.as_str()),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_workspace_that_imported_the_project() {
        let t = tempfile::tempdir().unwrap();
        let d = crate::project::canonical(t.path()).unwrap();
        let (ws, shop) = (d.join("my workspace"), d.join("git/shop"));
        std::fs::create_dir_all(&shop).unwrap();
        let at = ws.join(".metadata/.plugins/org.eclipse.core.resources/.projects/shop");
        std::fs::create_dir_all(&at).unwrap();
        let mut b = vec![0x40, 0xb1, 0x8b, 0x81, 0x23, 0xbc, 0x00, 0x14, 0x1a, 0x25, 0x96];
        let uri = shop.to_string_lossy().replace('\\', "/");
        let uri = if uri.starts_with('/') { uri } else { format!("/{uri}") };
        b.extend(format!("URI//file:{uri}").bytes());
        b.extend([0, 0, 0, 1, 7]);
        std::fs::write(at.join(".location"), b).unwrap();
        assert_eq!(locations(&ws), std::slice::from_ref(&shop));
        // 프로젝트와 같은 폴더에 있지 않아도 부모 폴더 옆에서 찾는다.
        let dirs = BTreeSet::from([shop.clone()]);
        assert_eq!(of_projects(&dirs, &shop), None);
        std::fs::rename(&ws, d.join("git/workspace")).unwrap();
        assert_eq!(of_projects(&dirs, &shop), Some(d.join("git/workspace")));
    }

    #[test]
    fn reads_records_and_jres() {
        let v = recorded("<key href=\"file:/C:/Users/a/eclipse%20ws/.metadata/.plugins/x/workspace.setup#/\"/>");
        assert_eq!(v, [PathBuf::from("C:/Users/a/eclipse ws")]);
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join(PREFS);
        std::fs::create_dir_all(&p).unwrap();
        let xml = r#"<?xml version\="1.0" encoding\="UTF-8" standalone\="no"?>\n<vmSettings defaultVM\="57,org.eclipse.jdt.internal.debug.ui.launcher.StandardVMType4,2222">\n<vmType id\="org.eclipse.jdt.internal.debug.ui.launcher.StandardVMType">\n<vm id\="1111" name\="jdk1.8.0_202" path\="C\:\\dev\\jdk1.8.0_202"/>\n<vm id\="2222" name\="jdk-17" path\="D\:\\jdk-17"/>\n</vmType>\n</vmSettings>\n"#;
        std::fs::write(
            p.join("org.eclipse.jdt.launching.prefs"),
            format!("eclipse.preferences.version=1\norg.eclipse.jdt.launching.PREF_VM_XML={xml}\n"),
        )
        .unwrap();
        let j = jres(t.path());
        assert_eq!(j.len(), 2);
        assert_eq!(
            (j[0].name.as_str(), j[0].home.to_str(), j[0].default),
            ("jdk1.8.0_202", Some("C:\\dev\\jdk1.8.0_202"), false)
        );
        assert!(j[1].default);
    }
}
