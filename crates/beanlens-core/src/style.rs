//! 파일의 들여쓰기. 프로젝트의 설정을 따르고, 없으면 파일이 쓰는 방식을 따른다.
//!
//! `.editorconfig` → IntelliJ 코드 스타일 → Eclipse 포맷터 → 파일 내용 → 언어 관례

use crate::project::{module_of, read_lossy};
use crate::run::xml;
use crate::tidy::Slot;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indent {
    pub size: usize,
    pub tabs: bool,
}

/// 코드를 정리할 때 따를 규칙
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Style {
    pub indent: Indent,
    /// `case`를 `switch`보다 한 단 들이는가. 설정에 없으면 모른다
    pub indent_case: Option<bool>,
    pub trim: bool,
    pub final_newline: bool,
    pub imports: Option<Vec<Slot>>,
}

pub fn style(root: &Path, path: &str, src: &str) -> Style {
    let ec = editorconfig_props(root, path);
    let idea = intellij_scheme(root);
    let java = ext(path) == "java";
    let idea_java = idea.as_ref().filter(|_| java);
    let jdt = |file: &str| {
        let f = Path::new(".settings").join(file);
        read_lossy(&root.join(module_of(path)).join(&f)).or_else(|| read_lossy(&root.join(f))).filter(|_| java)
    };
    let yes = |v: &str| v.trim().parse::<bool>().ok();
    let indent_case = ec
        .get("ij_java_indent_case_from_switch")
        .and_then(|v| yes(v))
        .filter(|_| java)
        .or_else(|| {
            let mut all = vec![];
            idea_java?.find("codeStyleSettings", &mut all);
            let o = all.into_iter().find(|c| c.attr("language") == Some("JAVA"))?;
            // 기본값(들인다)이면 파일에 적히지 않는다.
            Some(o.option("INDENT_CASE_FROM_SWITCH") != Some("false"))
        })
        .or_else(|| {
            let s = jdt("org.eclipse.jdt.core.prefs")?;
            yes(pref(&s, "org.eclipse.jdt.core.formatter.indent_switchstatements_compare_to_switch")?)
        });
    let imports = ec
        .get("ij_java_imports_layout")
        .filter(|_| java)
        .and_then(|v| import_tokens(v))
        .or_else(|| idea_java.and_then(import_table))
        .or_else(|| eclipse_order(pref(&jdt("org.eclipse.jdt.ui.prefs")?, "org.eclipse.jdt.ui.importorder")?));
    let flag = |k: &str, default: bool| ec.get(k).and_then(|v| yes(v)).unwrap_or(default);
    Style {
        indent: indent(root, path, src),
        indent_case,
        // Markdown처럼 줄 끝 공백에 뜻이 있는 파일도 있다.
        trim: flag("trim_trailing_whitespace", ext(path) != "md"),
        final_newline: flag("insert_final_newline", false),
        imports,
    }
}

fn pref<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    s.lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))
}

/// `*,|,javax.**,java.**,|,$*`
fn import_tokens(v: &str) -> Option<Vec<Slot>> {
    let mut out = vec![];
    for t in v.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        if t == "|" {
            out.push(Slot::Blank);
            continue;
        }
        let (t, is_static) = t.strip_prefix('$').map_or((t, false), |t| (t, true));
        // 모듈 import는 순서를 알 수 없어 건너뛴다. 파일에 있으면 정리하지 않게 된다.
        if t.contains(' ') {
            continue;
        }
        let name = t.trim_end_matches('*').trim_end_matches('.').to_string();
        out.push(Slot::Package { name, is_static });
    }
    complete(out)
}

fn import_table(x: &xml::El) -> Option<Vec<Slot>> {
    let mut all = vec![];
    x.find("JavaCodeStyleSettings", &mut all);
    let t = all.into_iter().chain([x]).find_map(|c| c.option_el("IMPORT_LAYOUT_TABLE"))?;
    let slots = t.all("value").flat_map(|v| &v.children).filter(|e| e.attr("module") != Some("true"));
    complete(
        slots
            .filter_map(|e| match e.name.as_str() {
                "emptyLine" => Some(Slot::Blank),
                "package" => Some(Slot::Package {
                    name: e.attr("name")?.to_string(),
                    is_static: e.attr("static") == Some("true"),
                }),
                _ => None,
            })
            .collect(),
    )
}

/// `\#;java;javax;org;com;` 묶음 사이마다 빈 줄을 둔다.
fn eclipse_order(v: &str) -> Option<Vec<Slot>> {
    let mut out = vec![];
    for t in v.split(';').map(|t| t.trim().trim_start_matches('\\')).filter(|t| !t.is_empty()) {
        let (name, is_static) = t.strip_prefix('#').map_or((t, false), |t| (t, true));
        if !out.is_empty() {
            out.push(Slot::Blank);
        }
        out.push(Slot::Package { name: name.to_string(), is_static });
    }
    (!out.is_empty()).then_some(out)
}

/// 나머지를 어디에 둘지 적혀 있지 않은 설정은 쓰지 않는다.
fn complete(v: Vec<Slot>) -> Option<Vec<Slot>> {
    v.iter().any(|s| matches!(s, Slot::Package { name, is_static: false } if name.is_empty())).then_some(v)
}

/// `path`는 프로젝트 폴더 기준 경로
pub fn indent(root: &Path, path: &str, src: &str) -> Indent {
    editorconfig(root, path)
        .or_else(|| intellij(root, path))
        .or_else(|| eclipse(root, path))
        .or_else(|| from_content(src, || siblings(root, path)))
        .unwrap_or(Indent {
            size: if matches!(ext(path), "yml" | "yaml" | "json" | "html") { 2 } else { 4 },
            tabs: false,
        })
}

fn ext(path: &str) -> &str {
    path.rsplit_once('.').map(|x| x.1).unwrap_or("")
}

fn sane(size: usize) -> usize {
    size.clamp(1, 16)
}

// ── .editorconfig ───────────────────────────────────────────

type Props = HashMap<String, String>;

/// 이 파일에 적용되는 모든 항목
fn editorconfig_props(root: &Path, path: &str) -> Props {
    let full = root.join(path);
    let mut p = Props::new();
    // 가까운 폴더의 설정이 이긴다.
    for dir in full.ancestors().skip(1) {
        let Some(s) = std::fs::metadata(dir.join(".editorconfig"))
            .ok()
            .filter(|m| m.len() < 256 * 1024)
            .and_then(|_| read_lossy(&dir.join(".editorconfig")))
        else {
            continue;
        };
        let Ok(rel) = full.strip_prefix(dir) else { break };
        let (here, top) = read_editorconfig(&s, &rel.to_string_lossy().replace('\\', "/"));
        for (k, v) in here {
            p.entry(k).or_insert(v);
        }
        if top {
            break;
        }
    }
    p
}

fn editorconfig(root: &Path, path: &str) -> Option<Indent> {
    let p = editorconfig_props(root, path);
    let num = |k: &str| p.get(k).and_then(|v| v.parse::<usize>().ok());
    let style = p.get("indent_style");
    let size = num("indent_size").or(num("tab_width"));
    if style.is_none() && size.is_none() {
        return None;
    }
    Some(Indent { size: sane(size.unwrap_or(4)), tabs: style.is_some_and(|s| s == "tab") })
}

fn read_editorconfig(s: &str, rel: &str) -> (Props, bool) {
    let (mut p, mut top, mut on, mut preamble) = (Props::new(), false, false, true);
    for l in s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(['#', ';'])) {
        if let Some(g) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            preamble = false;
            // `/`가 없는 무늬는 어느 폴더에서나 맞는다.
            on = match g.strip_prefix('/') {
                Some(g) => glob(g, rel),
                None if g.contains('/') => glob(g, rel),
                None => glob(g, rel.rsplit('/').next().unwrap_or(rel)),
            };
        } else if let Some((k, v)) = l.split_once('=') {
            let (k, v) = (k.trim().to_lowercase(), v.trim());
            if preamble {
                top |= k == "root" && v.eq_ignore_ascii_case("true");
            } else if on {
                // import 순서에는 대소문자가 있는 패키지 이름이 들어간다.
                let v = if k.starts_with("ij_") { v.to_string() } else { v.to_lowercase() };
                p.insert(k, v);
            }
        }
    }
    (p, top)
}

/// `*`, `**`, `?`, `{a,b}`, `[abc]`
fn glob(g: &str, s: &str) -> bool {
    fn go(g: &[u8], s: &[u8], fuel: &mut u32) -> bool {
        // 이상한 무늬 하나로 오래 걸리지 않게 한다.
        *fuel = fuel.saturating_sub(1);
        if *fuel == 0 {
            return false;
        }
        match g.first() {
            None => s.is_empty(),
            Some(b'*') => {
                let deep = g.get(1) == Some(&b'*');
                let rest = &g[if deep { 2 } else { 1 }..];
                (0..=s.len()).take_while(|i| deep || !s[..*i].contains(&b'/')).any(|i| go(rest, &s[i..], fuel))
            }
            Some(b'?') => s.first().is_some_and(|c| *c != b'/') && go(&g[1..], &s[1..], fuel),
            Some(b'{') => {
                let mut depth = 0;
                let Some(end) = g.iter().position(|c| {
                    depth += (*c == b'{') as i32 - (*c == b'}') as i32;
                    depth == 0
                }) else {
                    return false;
                };
                let (body, rest) = (&g[1..end], &g[end + 1..]);
                let (mut from, mut depth) = (0, 0);
                for i in 0..=body.len() {
                    let c = body.get(i).copied().unwrap_or(b',');
                    depth += (c == b'{') as i32 - (c == b'}') as i32;
                    if c == b',' && depth == 0 {
                        if go(&[&body[from..i], rest].concat(), s, fuel) {
                            return true;
                        }
                        from = i + 1;
                    }
                }
                false
            }
            Some(b'[') => {
                let Some(end) = g.iter().position(|c| *c == b']') else { return false };
                let (not, set) = match g[1..end].strip_prefix(b"!") {
                    Some(x) => (true, x),
                    None => (false, &g[1..end]),
                };
                s.first().is_some_and(|c| set.contains(c) != not) && go(&g[end + 1..], &s[1..], fuel)
            }
            Some(c) => s.first() == Some(c) && go(&g[1..], &s[1..], fuel),
        }
    }
    go(g.as_bytes(), s.as_bytes(), &mut 20_000)
}

// ── IDE 설정 ────────────────────────────────────────────────

fn intellij_scheme(root: &Path) -> Option<xml::El> {
    let dir = root.join(".idea/codeStyles");
    // 프로젝트 설정을 쓰지 않겠다고 적혀 있으면 이 파일은 예전 것이다.
    if let Some(c) = read_lossy(&dir.join("codeStyleConfig.xml"))
        && c.contains("USE_PER_PROJECT_SETTINGS")
        && !c.contains("value=\"true\"")
    {
        return None;
    }
    let mut x = xml::parse(&read_lossy(&dir.join("Project.xml"))?)?;
    // `<component><code_scheme>`에서 안쪽이 실제 설정이다.
    match x.children.iter().position(|c| c.name == "code_scheme") {
        Some(i) => Some(x.children.swap_remove(i)),
        None => Some(x),
    }
}

fn intellij(root: &Path, path: &str) -> Option<Indent> {
    let x = intellij_scheme(root)?;
    let lang = match ext(path) {
        "java" => "JAVA",
        "kt" | "kts" => "kotlin",
        "xml" => "XML",
        "yml" | "yaml" => "yaml",
        "json" => "JSON",
        "html" => "HTML",
        _ => return None,
    };
    let mut all = vec![];
    x.find("codeStyleSettings", &mut all);
    let o = all.into_iter().find(|c| c.attr("language") == Some(lang))?.all("indentOptions").next()?;
    // 기본값과 같은 항목은 파일에 적히지 않는다.
    let n = |k: &str| o.option(k).and_then(|v| v.parse().ok());
    let default = if lang == "yaml" || lang == "JSON" { 2 } else { 4 };
    Some(Indent {
        size: sane(n("INDENT_SIZE").unwrap_or(default)),
        tabs: o.option("USE_TAB_CHARACTER") == Some("true"),
    })
}

fn eclipse(root: &Path, path: &str) -> Option<Indent> {
    if ext(path) != "java" {
        return None;
    }
    let f = Path::new(".settings/org.eclipse.jdt.core.prefs");
    let s = read_lossy(&root.join(module_of(path)).join(f)).or_else(|| read_lossy(&root.join(f)))?;
    let get = |k: &str| {
        s.lines().find_map(|l| {
            l.trim().strip_prefix("org.eclipse.jdt.core.formatter.tabulation.")?.strip_prefix(k)?.strip_prefix('=')
        })
    };
    let char = get("char")?;
    Some(Indent {
        size: sane(get("size").and_then(|v| v.trim().parse().ok()).unwrap_or(4)),
        tabs: char.trim() != "space",
    })
}

/// 설정이 없으면 파일이 이미 쓰는 방식을 따른다.
/// 블록 안쪽 한 단계의 폭을 줄마다 센 것
#[derive(Default)]
struct Votes {
    tabs: usize,
    spaces: usize,
    /// 앞 줄보다 깊어진 폭
    steps: [usize; 9],
    /// 그중 블록이 열린 바로 다음 줄. 이어지는 줄은 보통 두 배로 들이므로 이쪽이 더 믿을 만하다
    opened: [usize; 9],
}

impl Votes {
    fn count(&mut self, src: &str) {
        let (mut before, mut open) = (0, false);
        for l in src.lines().take(2000) {
            let t = l.trim_start();
            // 주석의 ` *`는 들여쓰기가 아니다.
            if t.is_empty() || t.starts_with('*') {
                continue;
            }
            if l.starts_with('\t') {
                self.tabs += 1;
                continue;
            }
            let n = l.len() - t.len();
            self.spaces += (n > 0) as usize;
            if n > before && n - before <= 8 {
                self.steps[n - before] += 1;
                self.opened[n - before] += open as usize;
            }
            before = n;
            open = t.trim_end().ends_with('{');
        }
    }

    /// 가장 많은 폭과, 그것이 뚜렷한지
    fn winner(&self) -> Option<(Indent, bool)> {
        if self.tabs > self.spaces {
            return Some((Indent { size: 4, tabs: true }, self.tabs > 5));
        }
        let steps = if self.opened.iter().skip(2).any(|n| *n > 0) { &self.opened } else { &self.steps };
        let (size, n) = steps.iter().enumerate().skip(2).max_by_key(|(i, n)| (**n, 9 - i))?;
        let all: usize = steps.iter().sum();
        (*n > 0).then_some((Indent { size, tabs: false }, *n >= 4 && n * 3 >= all * 2))
    }
}

/// 이 파일만으로 뚜렷하지 않으면 이웃 파일도 함께 센다.
fn from_content(src: &str, more: impl FnOnce() -> Vec<String>) -> Option<Indent> {
    let mut v = Votes::default();
    v.count(src);
    if v.winner().is_none_or(|w| !w.1) {
        more().iter().for_each(|s| v.count(s));
    }
    v.winner().map(|w| w.0)
}

fn siblings(root: &Path, path: &str) -> Vec<String> {
    let full = root.join(path);
    let Some(dir) = full.parent().and_then(|d| std::fs::read_dir(d).ok()) else { return vec![] };
    let mut all: Vec<_> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| *p != full && p.extension().is_some_and(|e| e == ext(path)))
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() < 256 * 1024))
        .collect();
    all.sort();
    all.iter().take(8).filter_map(|p| read_lossy(p)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(files: &[(&str, &str)]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for (p, s) in files {
            let f = d.path().join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, s).unwrap();
        }
        d
    }

    #[test]
    fn asks_the_neighbours_when_the_file_is_unclear() {
        let long = "class B {\n    void a() {\n        b();\n    }\n\n    void b() {\n        c();\n    }\n}\n";
        let d = dir(&[("a/B.java", long), ("a/C.java", long), ("a/x.xml", "<a>\n  <b/>\n</a>")]);
        assert_eq!(at(&d, "a/A.java", "class A {\n       int a;\n}\n"), (4, false));
        assert_eq!(at(&d, "b/A.java", "class A {\n  int a;\n}\n"), (2, false));
    }

    #[test]
    fn wrapped_lines_do_not_decide_the_width() {
        let s = "class A {\n  B b() {\n    return c\n        .d()\n            .e()\n        .f()\n            .g();\n  }\n}\n";
        assert_eq!(from_content(s, Vec::new), Some(Indent { size: 2, tabs: false }));
        assert_eq!(from_content("a:\n  b:\n    c: 1\n", Vec::new), Some(Indent { size: 2, tabs: false }));
    }

    fn at(d: &tempfile::TempDir, p: &str, src: &str) -> (usize, bool) {
        let i = indent(d.path(), p, src);
        (i.size, i.tabs)
    }

    #[test]
    fn globs() {
        for (g, s, want) in [
            ("*", "A.java", true),
            ("*.java", "A.kt", false),
            ("*.{java,kt}", "A.kt", true),
            ("{*.kt,*.kts}", "b.kts", true),
            ("src/**.java", "src/a/b/A.java", true),
            ("src/*.java", "src/a/A.java", false),
            ("[!a].java", "b.java", true),
            ("{", "{", false),
            ("****************************a", &"b".repeat(200), false),
        ] {
            assert_eq!(glob(g, s), want, "{g} {s}");
        }
    }

    #[test]
    fn editorconfig_wins_and_the_nearest_file_first() {
        let d = dir(&[
            (
                ".editorconfig",
                "root = true\n[*]\nindent_style = space\nindent_size = 4\n[*.{yml,yaml}]\nindent_size = 2\n",
            ),
            ("api/.editorconfig", "[*.java]\nindent_style=tab\ntab_width=8\n"),
            (".idea/codeStyles/Project.xml", "<component/>"),
        ]);
        assert_eq!(at(&d, "src/A.java", ""), (4, false));
        assert_eq!(at(&d, "src/a.yml", ""), (2, false));
        // 크기는 가까운 파일에 없어서 위 파일의 것을 쓴다.
        assert_eq!(at(&d, "api/src/A.java", ""), (4, true));
    }

    #[test]
    fn ide_settings() {
        let style = r#"<component name="ProjectCodeStyleConfiguration"><code_scheme name="Project" version="173">
            <codeStyleSettings language="JAVA"><indentOptions><option name="INDENT_SIZE" value="2" /></indentOptions></codeStyleSettings>
            <codeStyleSettings language="kotlin"><indentOptions><option name="USE_TAB_CHARACTER" value="true" /></indentOptions></codeStyleSettings>
        </code_scheme></component>"#;
        let d = dir(&[(".idea/codeStyles/Project.xml", style)]);
        assert_eq!(
            (at(&d, "A.java", ""), at(&d, "A.kt", ""), at(&d, "a.xml", "")),
            ((2, false), (4, true), (4, false))
        );
        let prefs = "eclipse.preferences.version=1\norg.eclipse.jdt.core.formatter.tabulation.char=tab\norg.eclipse.jdt.core.formatter.tabulation.size=8\n";
        let d = dir(&[("api/.settings/org.eclipse.jdt.core.prefs", prefs)]);
        assert_eq!(
            (at(&d, "api/src/main/java/A.java", ""), at(&d, "api/src/main/java/A.kt", "")),
            ((8, true), (4, false))
        );
    }

    #[test]
    fn falls_back_to_the_file_itself() {
        let d = dir(&[]);
        assert_eq!(at(&d, "A.java", "class A {\n\tint a;\n\tvoid b() {\n\t\tc();\n\t}\n}"), (4, true));
        assert_eq!(at(&d, "A.java", "class A {\n  /**\n   * x\n   */\n  void b() {\n    c();\n  }\n}"), (2, false));
        assert_eq!((at(&d, "A.java", ""), at(&d, "a.yml", "")), ((4, false), (2, false)));
    }
}
