//! 파일의 들여쓰기. 프로젝트의 설정을 따르고, 없으면 파일이 쓰는 방식을 따른다.
//!
//! `.editorconfig` → IntelliJ 코드 스타일 → Eclipse 포맷터 → 파일 내용 → 언어 관례

use crate::project::{module_of, read_lossy};
use crate::run::xml;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indent {
    pub size: usize,
    pub tabs: bool,
}

/// `path`는 프로젝트 폴더 기준 경로
pub fn indent(root: &Path, path: &str, src: &str) -> Indent {
    editorconfig(root, path)
        .or_else(|| intellij(root, path))
        .or_else(|| eclipse(root, path))
        .or_else(|| from_content(src))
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

#[derive(Default)]
struct Props {
    style: Option<String>,
    size: Option<String>,
    tab: Option<String>,
}

fn editorconfig(root: &Path, path: &str) -> Option<Indent> {
    let full = root.join(path);
    let mut p = Props::default();
    // 가까운 폴더의 설정이 이긴다.
    for dir in full.ancestors().skip(1) {
        let Some(s) = std::fs::metadata(dir.join(".editorconfig"))
            .ok()
            .filter(|m| m.len() < 256 * 1024)
            .and_then(|_| read_lossy(&dir.join(".editorconfig")))
        else {
            continue;
        };
        let rel = full.strip_prefix(dir).ok()?.to_string_lossy().replace('\\', "/");
        let (here, top) = read_editorconfig(&s, &rel);
        p.style = p.style.or(here.style);
        p.size = p.size.or(here.size);
        p.tab = p.tab.or(here.tab);
        if top {
            break;
        }
    }
    let num = |v: &Option<String>| v.as_ref().and_then(|v| v.parse::<usize>().ok());
    let tabs = p.style.as_deref() == Some("tab");
    let size = num(&p.size).or(num(&p.tab));
    if p.style.is_none() && size.is_none() {
        return None;
    }
    Some(Indent { size: sane(size.unwrap_or(4)), tabs })
}

fn read_editorconfig(s: &str, rel: &str) -> (Props, bool) {
    let (mut p, mut top, mut on, mut preamble) = (Props::default(), false, false, true);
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
            let (k, v) = (k.trim().to_lowercase(), v.trim().to_lowercase());
            match k.as_str() {
                "root" if preamble => top = v == "true",
                "indent_style" if on => p.style = Some(v),
                "indent_size" if on => p.size = Some(v),
                "tab_width" if on => p.tab = Some(v),
                _ => {}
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

fn intellij(root: &Path, path: &str) -> Option<Indent> {
    let dir = root.join(".idea/codeStyles");
    // 프로젝트 설정을 쓰지 않겠다고 적혀 있으면 이 파일은 예전 것이다.
    if let Some(c) = read_lossy(&dir.join("codeStyleConfig.xml"))
        && c.contains("USE_PER_PROJECT_SETTINGS")
        && !c.contains("value=\"true\"")
    {
        return None;
    }
    let x = xml::parse(&read_lossy(&dir.join("Project.xml"))?)?;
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
fn from_content(src: &str) -> Option<Indent> {
    let (mut tabs, mut spaces) = (0, 0);
    let mut steps = [0usize; 9];
    let mut before = 0;
    for l in src.lines().take(2000) {
        let t = l.trim_start();
        // 주석의 ` *`는 들여쓰기가 아니다.
        if t.is_empty() || t.starts_with('*') {
            continue;
        }
        if l.starts_with('\t') {
            tabs += 1;
            continue;
        }
        let n = l.len() - t.len();
        spaces += (n > 0) as usize;
        if n > before && n - before <= 8 {
            steps[n - before] += 1;
        }
        before = n;
    }
    if tabs > spaces {
        return Some(Indent { size: 4, tabs: true });
    }
    let (size, n) = steps.iter().enumerate().skip(2).max_by_key(|(i, n)| (**n, 9 - i))?;
    (*n > 0).then_some(Indent { size, tabs: false })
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
