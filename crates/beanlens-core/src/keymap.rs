//! IntelliJ와 Eclipse의 단축키. 이 도구에 있는 동작의 것만 다룬다.
//!
//! 키는 `ctrl-alt-shift-cmd-l`처럼 적는다. 이어서 누르는 키는 공백으로 나눈다.

use crate::project::read_lossy;
use crate::run::xml::{self, El};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Act {
    Run,
    Debug,
    Stop,
    Breakpoint,
    Continue,
    Over,
    Into,
    Out,
    Save,
    Tidy,
    Find,
    Refresh,
    Update,
}

impl Act {
    pub const ALL: [Act; 13] = [
        Act::Run,
        Act::Debug,
        Act::Stop,
        Act::Breakpoint,
        Act::Continue,
        Act::Over,
        Act::Into,
        Act::Out,
        Act::Save,
        Act::Tidy,
        Act::Find,
        Act::Refresh,
        Act::Update,
    ];

    fn intellij(self) -> &'static str {
        match self {
            Act::Run => "Run",
            Act::Debug => "Debug",
            Act::Stop => "Stop",
            Act::Breakpoint => "ToggleLineBreakpoint",
            Act::Continue => "Resume",
            Act::Over => "StepOver",
            Act::Into => "StepInto",
            Act::Out => "StepOut",
            Act::Save => "SaveAll",
            Act::Tidy => "ReformatCode",
            Act::Find => "GotoFile",
            Act::Refresh => "Synchronize",
            Act::Update => "UpdateRunningApplication",
        }
    }

    /// 명령 이름과, 그 기본 키가 걸린 문맥의 이름 일부
    fn eclipse(self) -> (&'static str, &'static str) {
        match self {
            Act::Run => ("org.eclipse.debug.ui.commands.RunLast", "window"),
            Act::Debug => ("org.eclipse.debug.ui.commands.DebugLast", "window"),
            Act::Stop => ("org.eclipse.debug.ui.commands.Terminate", "debugging"),
            Act::Breakpoint => ("org.eclipse.debug.ui.commands.ToggleBreakpoint", "window"),
            Act::Continue => ("org.eclipse.debug.ui.commands.Resume", "debugging"),
            Act::Over => ("org.eclipse.debug.ui.commands.StepOver", "debugging"),
            Act::Into => ("org.eclipse.debug.ui.commands.StepInto", "debugging"),
            Act::Out => ("org.eclipse.debug.ui.commands.StepReturn", "debugging"),
            Act::Save => ("org.eclipse.ui.file.save", "window"),
            Act::Tidy => ("org.eclipse.jdt.ui.edit.text.java.format", "javaEditorScope"),
            Act::Find => ("org.eclipse.ui.navigate.openResource", "window"),
            Act::Refresh => ("org.eclipse.ui.file.refresh", "window"),
            Act::Update => ("org.eclipse.wst.server.publish", "window"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    #[default]
    IntelliJ,
    Eclipse,
}

pub type Keys = Vec<(Act, Vec<String>)>;

/// 두 IDE의 기본 단축키
pub fn preset(p: Preset, mac: bool) -> Keys {
    let table: [(Act, &str, &str); 13] = match p {
        // 앞은 Windows와 Linux, 뒤는 macOS. 여럿이면 `|`로 나눈다.
        Preset::IntelliJ => [
            (Act::Run, "shift-f10", "ctrl-r|shift-f10"),
            (Act::Debug, "shift-f9", "ctrl-d|shift-f9"),
            (Act::Stop, "ctrl-f2", "cmd-f2"),
            (Act::Breakpoint, "ctrl-f8", "cmd-f8"),
            (Act::Continue, "f9", "alt-cmd-r|f9"),
            (Act::Over, "f8", "f8"),
            (Act::Into, "f7", "f7"),
            (Act::Out, "shift-f8", "shift-f8"),
            (Act::Save, "ctrl-s", "cmd-s"),
            (Act::Tidy, "ctrl-alt-l", "alt-cmd-l"),
            (Act::Find, "ctrl-shift-n", "shift-cmd-o"),
            (Act::Refresh, "ctrl-alt-y", "alt-cmd-y"),
            (Act::Update, "ctrl-f10", "cmd-f10"),
        ],
        Preset::Eclipse => [
            (Act::Run, "ctrl-f11", "shift-cmd-f11"),
            (Act::Debug, "f11", "cmd-f11"),
            (Act::Stop, "ctrl-f2", "cmd-f2"),
            (Act::Breakpoint, "ctrl-shift-b", "shift-cmd-b"),
            (Act::Continue, "f8", "f8"),
            (Act::Over, "f6", "f6"),
            (Act::Into, "f5", "f5"),
            (Act::Out, "f7", "f7"),
            (Act::Save, "ctrl-s", "cmd-s"),
            (Act::Tidy, "ctrl-shift-f", "shift-cmd-f"),
            (Act::Find, "ctrl-shift-r", "shift-cmd-r"),
            (Act::Refresh, "f5", "f5"),
            (Act::Update, "ctrl-alt-p", "alt-cmd-p"),
        ],
    };
    table.iter().map(|(a, pc, m)| (*a, if mac { m } else { pc }.split('|').map(str::to_string).collect())).collect()
}

/// 가져온 단축키. 바꾸지 않은 것까지 모두 들어 있다
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imported {
    pub name: String,
    pub keys: Keys,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub map: Imported,
    /// 기본값과 다른 동작의 수
    pub changed: usize,
    /// 쓸 수 없어서 뺀 키 (원래 표기)
    pub dropped: Vec<String>,
    /// 바탕이 된 기본 키맵을 몰라 IntelliJ의 것으로 대신했다
    pub unknown_base: Option<String>,
}

fn env_dir(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn home() -> Option<PathBuf> {
    env_dir(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}

fn dirs_in(d: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(d).map(|r| r.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default()
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

// ── IntelliJ ────────────────────────────────────────────────

/// IntelliJ의 설정 폴더. 여러 버전이 있으면 마지막에 쓴 것
pub fn intellij_dir() -> Option<PathBuf> {
    intellij_dirs().into_iter().next()
}

/// 이 컴퓨터의 IntelliJ 설정 폴더. 최근에 쓴 것부터
pub fn intellij_dirs() -> Vec<PathBuf> {
    find_intellij_dirs().unwrap_or_default()
}

fn find_intellij_dirs() -> Option<Vec<PathBuf>> {
    let home = home()?;
    let base = if cfg!(windows) {
        env_dir("APPDATA")?
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        env_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"))
    };
    let idea =
        |p: &PathBuf| ["IntelliJIdea", "IdeaIC"].iter().any(|n| name_of(p).trim_start_matches('.').starts_with(n));
    let mut all: Vec<PathBuf> = dirs_in(&base.join("JetBrains")).into_iter().filter(idea).collect();
    // 2019.3까지 쓰던 자리
    if cfg!(target_os = "macos") {
        all.extend(dirs_in(&home.join("Library/Preferences")).into_iter().filter(idea));
    } else {
        all.extend(dirs_in(&home).into_iter().filter(idea).map(|d| d.join("config")));
    }
    all.retain(|d| d.join("options").is_dir());
    all.sort_by_key(|d| std::cmp::Reverse(modified(&d.join("options"))));
    Some(all)
}

fn modified(p: &Path) -> SystemTime {
    std::fs::metadata(p).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH)
}

pub fn from_intellij(config: &Path, mac: bool) -> Found {
    let os = if mac {
        "mac"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    let active = [config.join("options").join(os).join("keymap.xml"), config.join("options/keymap.xml")]
        .iter()
        .find_map(|f| {
            let x = xml::parse(&read_lossy(f)?)?;
            let mut v = vec![];
            x.find("active_keymap", &mut v);
            v.first()?.attr("name").map(str::to_string)
        })
        .unwrap_or_else(|| if mac { "Mac OS X 10.5+" } else { "$default" }.into());
    let maps: Vec<El> = std::fs::read_dir(config.join("keymaps"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "xml"))
        .filter_map(|e| xml::parse(&read_lossy(&e.path())?))
        .collect();
    let map = |n: &str| maps.iter().find(|m| m.attr("name") == Some(n));

    // 사용자가 만든 키맵이 다른 사용자 키맵을 바탕으로 할 수도 있다.
    let mut chain = vec![];
    let mut at = active.clone();
    while let Some(m) = map(&at).filter(|_| chain.len() < 16) {
        chain.push(m);
        at = m.attr("parent").unwrap_or("$default").to_string();
    }
    let known = |n: &str| {
        ["$default", "Default", "Windows", "macOS", "Mac OS X"].iter().any(|k| n.starts_with(k))
            || n.contains("Eclipse")
    };
    let base = if at.contains("Eclipse") { Preset::Eclipse } else { Preset::IntelliJ };
    let on_mac = if known(&at) { at.to_lowercase().contains("mac") } else { mac };
    let mut keys = preset(base, on_mac);
    let before = keys.clone();
    let mut dropped = vec![];
    for m in chain.iter().rev() {
        for (act, k) in &mut keys {
            // 적혀 있으면 바탕의 것을 통째로 대신한다. 비어 있으면 지운 것이다.
            let Some(a) = m.all("action").find(|a| a.attr("id") == Some(act.intellij())) else { continue };
            k.clear();
            for s in a.all("keyboard-shortcut") {
                let Some(first) = s.attr("first-keystroke") else { continue };
                let raw = [Some(first), s.attr("second-keystroke")];
                let raw: Vec<&str> = raw.into_iter().flatten().collect();
                match raw.iter().map(|r| awt(r)).collect::<Option<Vec<_>>>().filter(|v| safe(v)) {
                    Some(v) => k.push(join(&v)),
                    None => dropped.push(raw.join(", ")),
                }
            }
        }
    }
    let changed = keys.iter().zip(&before).filter(|(a, b)| a != b).count();
    let name = if active.starts_with('$') { "IntelliJ".into() } else { active };
    let unknown_base = (!known(&at)).then_some(at);
    Found { map: Imported { name, keys }, changed, dropped, unknown_base }
}

/// `control alt L`, `shift F10`
fn awt(s: &str) -> Option<Stroke> {
    let mut k = Stroke::default();
    let mut words: Vec<&str> = s.split_whitespace().filter(|w| *w != "pressed").collect();
    let key = words.pop()?;
    for w in words {
        match w {
            "ctrl" | "control" => k.ctrl = true,
            "alt" => k.alt = true,
            "shift" => k.shift = true,
            "meta" => k.cmd = true,
            _ => return None,
        }
    }
    k.key = match key {
        "BACK_SPACE" => "backspace",
        "SLASH" => "/",
        "BACK_SLASH" => "\\",
        "PERIOD" => ".",
        "COMMA" => ",",
        "SEMICOLON" => ";",
        "QUOTE" => "'",
        "EQUALS" => "=",
        "MINUS" => "-",
        "OPEN_BRACKET" => "[",
        "CLOSE_BRACKET" => "]",
        "BACK_QUOTE" => "`",
        _ => return k.named(key),
    }
    .into();
    Some(k)
}

// ── Eclipse ─────────────────────────────────────────────────

const UI_PREFS: &str = ".metadata/.plugins/org.eclipse.core.runtime/.settings/org.eclipse.ui.workbench.prefs";

/// 프로젝트가 들어 있는 작업 공간이나 흔히 쓰는 자리에서 찾는다. 없으면 사용자가 고르게 한다.
pub fn eclipse_workspace(root: &Path) -> Option<PathBuf> {
    let is = |p: &PathBuf| p.join(".metadata").is_dir();
    if let Some(p) = root.ancestors().map(Path::to_path_buf).find(is) {
        return Some(p);
    }
    let home = home()?;
    let mut all = vec![home.join("eclipse-workspace"), home.join("workspace")];
    let spring = |p: &PathBuf| name_of(p).starts_with("workspace-spring");
    all.extend(dirs_in(&home.join("Documents")).into_iter().filter(spring));
    all.into_iter().filter(is).max_by_key(|p| modified(&p.join(UI_PREFS)))
}

/// 작업 공간이 아니면 `None`
pub fn from_eclipse(workspace: &Path, mac: bool) -> Option<Found> {
    if !workspace.join(".metadata").is_dir() {
        return None;
    }
    let mut keys = preset(Preset::Eclipse, mac);
    let before = keys.clone();
    let mut dropped = vec![];
    let prefs = read_lossy(&workspace.join(UI_PREFS)).unwrap_or_default();
    let value = prefs.lines().find_map(|l| l.strip_prefix("org.eclipse.ui.commands=")).map(unescape);
    if let Some(x) = value.and_then(|v| xml::parse(&v)) {
        let own = |b: &&El| b.attr("platform").is_none_or(|p| (p == "carbon" || p == "cocoa") == mac);
        for b in x.all("keyBinding").filter(own) {
            let Some(raw) = b.attr("keySequence") else { continue };
            let stroke = raw.split_whitespace().map(|s| swt(s, mac)).collect::<Option<Vec<_>>>().filter(|v| safe(v));
            let context = b.attr("contextId").unwrap_or("org.eclipse.ui.contexts.window");
            match b.attr("commandId") {
                Some(c) => {
                    let Some((_, k)) = keys.iter_mut().find(|(a, _)| a.eclipse().0 == c) else { continue };
                    match stroke {
                        Some(v) if k.contains(&join(&v)) => {}
                        Some(v) => k.push(join(&v)),
                        None => dropped.push(raw.to_string()),
                    }
                }
                // 명령이 없으면 그 자리의 기본 키를 지운 것이다.
                None => {
                    let Some(s) = stroke.map(|v| join(&v)) else { continue };
                    for ((a, k), (_, base)) in keys.iter_mut().zip(&before) {
                        if context.to_lowercase().contains(&a.eclipse().1.to_lowercase()) && base.contains(&s) {
                            k.retain(|x| *x != s);
                        }
                    }
                }
            }
        }
    }
    let changed = keys.iter().zip(&before).filter(|(a, b)| a != b).count();
    Some(Found { map: Imported { name: "Eclipse".into(), keys }, changed, dropped, unknown_base: None })
}

/// Java 설정 파일의 `\=`, `\n`, `\uXXXX`
pub(crate) fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let hex: String = it.by_ref().take(4).collect();
                out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('\u{fffd}'));
            }
            Some(x) => out.push(x),
            None => {}
        }
    }
    out
}

/// `M1+M2+F`, `CTRL+ALT+ARROW_UP`
fn swt(s: &str, mac: bool) -> Option<Stroke> {
    let mut k = Stroke::default();
    // 키가 `+`이면 `CTRL++`가 된다.
    let (mods, key) = match s.strip_suffix("++") {
        Some(m) => (m, "+"),
        None => s.rsplit_once('+').unwrap_or(("", s)),
    };
    for m in mods.split('+').filter(|m| !m.is_empty()) {
        match m {
            "M1" if mac => k.cmd = true,
            "M1" | "CTRL" => k.ctrl = true,
            "M4" if mac => k.ctrl = true,
            "M2" | "SHIFT" => k.shift = true,
            "M3" | "ALT" => k.alt = true,
            "COMMAND" => k.cmd = true,
            _ => return None,
        }
    }
    k.key = match key {
        "ESC" => "escape",
        "CR" => "enter",
        "BS" => "backspace",
        "DEL" => "delete",
        "ARROW_UP" => "up",
        "ARROW_DOWN" => "down",
        "ARROW_LEFT" => "left",
        "ARROW_RIGHT" => "right",
        _ => {
            let mut one = key.chars();
            match (one.next(), one.next()) {
                (Some(c), None) if c.is_ascii_punctuation() => key,
                _ => return k.named(key),
            }
        }
    }
    .into();
    Some(k)
}

// ── 키 ──────────────────────────────────────────────────────

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Stroke {
    ctrl: bool,
    alt: bool,
    shift: bool,
    cmd: bool,
    key: String,
}

impl Stroke {
    /// 두 IDE가 같은 이름으로 부르는 키
    fn named(mut self, key: &str) -> Option<Self> {
        let l = key.to_ascii_lowercase();
        let one = l.len() == 1 && l.as_bytes()[0].is_ascii_alphanumeric();
        self.key = match l.as_str() {
            "enter" | "escape" | "space" | "tab" | "delete" | "insert" | "home" | "end" | "up" | "down" | "left"
            | "right" => l,
            "page_up" => "pageup".into(),
            "page_down" => "pagedown".into(),
            _ if one || function_key(&l) => l,
            _ => return None,
        };
        Some(self)
    }
}

fn function_key(k: &str) -> bool {
    k.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=24).contains(&n))
}

/// 첫 키가 글자 입력이나 커서 이동을 가로막으면 쓰지 않는다.
fn safe(v: &[Stroke]) -> bool {
    v.first().is_some_and(|k| k.ctrl || k.alt || k.cmd || function_key(&k.key))
}

fn join(v: &[Stroke]) -> String {
    let one = |k: &Stroke| {
        let mut s = String::new();
        for (on, n) in [(k.ctrl, "ctrl-"), (k.alt, "alt-"), (k.shift, "shift-"), (k.cmd, "cmd-")] {
            if on {
                s.push_str(n);
            }
        }
        s + &k.key
    };
    v.iter().map(one).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(f: &Found, a: Act) -> String {
        f.map.keys.iter().find(|(x, _)| *x == a).unwrap().1.join("|")
    }

    fn write(d: &Path, p: &str, s: &str) {
        let f = d.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, s).unwrap();
    }

    #[test]
    fn intellij_user_maps_override_their_parents() {
        let d = tempfile::tempdir().unwrap();
        let w = |p: &str, s: &str| write(d.path(), p, s);
        w(
            "options/keymap.xml",
            r#"<application><component name="KeymapManager"><active_keymap name="Mine" /></component></application>"#,
        );
        w(
            "keymaps/a.xml",
            r#"<keymap version="1" name="Mine" parent="Team">
                 <action id="StepOver"><keyboard-shortcut first-keystroke="F10" /></action>
                 <action id="Run"><keyboard-shortcut first-keystroke="ctrl K" second-keystroke="R" />
                                  <keyboard-shortcut first-keystroke="R" /></action>
                 <action id="Stop" />
               </keymap>"#,
        );
        w(
            "keymaps/b.xml",
            r#"<keymap version="1" name="Team" parent="Windows">
                 <action id="StepOver"><keyboard-shortcut first-keystroke="F12" /></action>
                 <action id="ReformatCode"><keyboard-shortcut first-keystroke="shift control alt BACK_SLASH" />
                                           <mouse-shortcut keystroke="button2" /></action>
               </keymap>"#,
        );
        let f = from_intellij(d.path(), false);
        assert_eq!((f.map.name.as_str(), f.changed), ("Mine", 4));
        assert_eq!(keys(&f, Act::Over), "f10");
        assert_eq!(keys(&f, Act::Run), "ctrl-k r");
        assert_eq!(keys(&f, Act::Stop), "");
        assert_eq!(keys(&f, Act::Tidy), "ctrl-alt-shift-\\");
        assert_eq!(keys(&f, Act::Continue), "f9");
        assert_eq!((f.dropped, f.unknown_base), (vec!["R".to_string()], None));
    }

    #[test]
    fn intellij_bases_and_missing_files() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(from_intellij(d.path(), false).map.keys, preset(Preset::IntelliJ, false));
        assert_eq!(from_intellij(d.path(), true).map.keys, preset(Preset::IntelliJ, true));
        let os = if cfg!(windows) { "windows" } else { "linux" };
        let active = |n: &str| {
            write(d.path(), &format!("options/{os}/keymap.xml"), &format!("<a><active_keymap name=\"{n}\"/></a>"));
            from_intellij(d.path(), false)
        };
        assert_eq!(active("Eclipse").map.keys, preset(Preset::Eclipse, false));
        let vs = active("Visual Studio");
        assert_eq!((vs.unknown_base.as_deref(), vs.changed), (Some("Visual Studio"), 0));
        // 서로를 바탕으로 하는 잘못된 파일에서도 끝난다.
        write(d.path(), "keymaps/x.xml", r#"<keymap name="Visual Studio" parent="Visual Studio"/>"#);
        active("Visual Studio");
    }

    #[test]
    fn eclipse_adds_and_removes_defaults() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(from_eclipse(d.path(), false), None);
        let bind = |cmd: &str, ctx: &str, k: &str| {
            let c = if cmd.is_empty() { String::new() } else { format!("commandId\\=\"{cmd}\" ") };
            format!("<keyBinding {c}contextId\\=\"{ctx}\" keySequence\\=\"{k}\"/>\\n")
        };
        let x = [
            bind("", "org.eclipse.debug.ui.debugging", "F5"),
            bind("org.eclipse.debug.ui.commands.StepInto", "org.eclipse.debug.ui.debugging", "CTRL+ARROW_DOWN"),
            bind("org.eclipse.debug.ui.commands.RunLast", "org.eclipse.ui.contexts.window", "M1+M3+R X"),
            bind("org.eclipse.ui.file.save", "org.eclipse.ui.contexts.window", "S"),
            bind("other.command", "org.eclipse.ui.contexts.window", "F6"),
        ]
        .concat();
        let head =
            "eclipse.preferences.version=1\norg.eclipse.ui.commands=<?xml version\\=\"1.0\" encoding\\=\"UTF-8\"?>\\n";
        write(
            d.path(),
            UI_PREFS,
            &format!("{head}<org.eclipse.ui.commands>{x}</org.eclipse.ui.commands>\nPLUGINS=1\n"),
        );
        let f = from_eclipse(d.path(), false).unwrap();
        assert_eq!(keys(&f, Act::Into), "ctrl-down");
        assert_eq!(keys(&f, Act::Refresh), "f5", "다른 문맥의 같은 키는 남는다");
        assert_eq!(keys(&f, Act::Run), "ctrl-f11|ctrl-alt-r x");
        assert_eq!(keys(&f, Act::Over), "f6");
        assert_eq!((f.changed, f.dropped), (2, vec!["S".to_string()]));
        assert_eq!(keys(&from_eclipse(d.path(), true).unwrap(), Act::Run), "shift-cmd-f11|alt-cmd-r x");
        assert_eq!(eclipse_workspace(&d.path().join("a/b")), Some(d.path().into()));
    }

    #[test]
    fn reads_key_names() {
        let a = |s| awt(s).map(|k| join(&[k]));
        assert_eq!(a("control alt L").as_deref(), Some("ctrl-alt-l"));
        assert_eq!(a("meta pressed PAGE_UP").as_deref(), Some("cmd-pageup"));
        assert_eq!(a("ctrl NUMPAD0"), None);
        assert_eq!(a("ctrl F0"), None);
        let e = |s| swt(s, false).map(|k| join(&[k]));
        assert_eq!(e("CTRL++").as_deref(), Some("ctrl-+"));
        assert_eq!(e("M1+-").as_deref(), Some("ctrl--"));
        assert_eq!(e("NUMPAD_ADD"), None);
    }
}
