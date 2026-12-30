//! 프로젝트 폴더를 훑어 파일마다 사실을 뽑는다. 빌드 도구는 실행하지 않는다.

use crate::facts::{Lang, SourceFacts};
use crate::parse::{config, java, kotlin, mybatis};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// 이보다 큰 파일은 생성된 파일로 보고 읽지 않는다.
const MAX_FILE: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Java,
    Kotlin,
    Xml,
    Config,
    Build,
}

#[derive(Debug)]
pub enum FileData {
    Source(Lang, SourceFacts),
    Mapper(mybatis::MapperFacts),
    Config(Vec<config::ConfigEntry>),
    Build(BuildFacts),
    /// 매퍼가 아닌 XML 등
    Other,
}

#[derive(Debug)]
pub struct FileFacts {
    /// 프로젝트 폴더 기준 경로. 구분자는 항상 `/`
    pub path: String,
    pub is_test: bool,
    pub data: FileData,
}

#[derive(Debug, Default, Clone)]
pub struct BuildFacts {
    /// `그룹:이름` → 버전(없으면 빈 문자열)
    pub deps: BTreeMap<String, String>,
    pub boot_version: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Project {
    pub root: PathBuf,
    pub files: Vec<Arc<FileFacts>>,
    /// 크기 때문에 읽지 않은 파일
    pub skipped: Vec<String>,
    /// 분석하지 않는 나머지 파일: 문서, 그림, 화면 파일 등. 이름만 안다
    pub others: Vec<String>,
    /// UTF-8이 아닌 소스가 있다
    pub legacy: bool,
}

/// 빌드 결과와 내려받은 것이 든 폴더. 소스 안에서는 `build` 같은 이름이 패키지일 수 있다.
impl FileFacts {
    /// 소스 파일이 아니면 부르지 않는다. 타입의 번호는 소스 파일에서만 나온다
    pub(crate) fn source(&self) -> &SourceFacts {
        match &self.data {
            FileData::Source(_, s) => s,
            _ => unreachable!("타입은 소스 파일에만 있다"),
        }
    }
}

pub fn is_output(dir: &str, in_src: bool) -> bool {
    dir == "node_modules" || (!in_src && matches!(dir, "target" | "build" | "out" | "bin" | "dist"))
}

/// 운영체제가 폴더마다 만들어 두는 파일
fn is_litter(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini")
}

pub fn kind_of(path: &str) -> Option<FileKind> {
    let name = path.rsplit('/').next()?;
    Some(match name {
        "pom.xml"
        | "build.gradle"
        | "build.gradle.kts"
        | "settings.gradle"
        | "settings.gradle.kts"
        | "libs.versions.toml"
        | "gradle.properties" => FileKind::Build,
        n if n.ends_with(".java") => FileKind::Java,
        n if n.ends_with(".kt") => FileKind::Kotlin,
        n if n.ends_with(".xml") => FileKind::Xml,
        n if (n.starts_with("application") || n.starts_with("bootstrap"))
            && (n.ends_with(".yml") || n.ends_with(".yaml") || n.ends_with(".properties")) =>
        {
            FileKind::Config
        }
        _ => return None,
    })
}

pub fn is_test(path: &str) -> bool {
    path.split('/')
        .collect::<Vec<_>>()
        .windows(2)
        .any(|w| w[0] == "src" && (w[1] == "test" || w[1] == "testFixtures" || w[1].ends_with("Test") || w[1] == "it"))
}

/// 멀티 모듈에서 파일이 속한 모듈. 루트 모듈이면 빈 문자열.
pub fn module_of(path: &str) -> &str {
    if let Some(p) = path.strip_prefix("src/") {
        let _ = p;
        return "";
    }
    match path.find("/src/") {
        Some(i) => &path[..i],
        None => path.rsplit_once('/').map(|x| x.0).unwrap_or(""),
    }
}

pub fn parse_file(path: &str, src: &str) -> FileFacts {
    // 테스트 코드에서는 무엇을 실행할 수 있는지만 알면 된다. 흐름은 운영 코드에서만 찾는다.
    let is_test = is_test(path);
    let data = match kind_of(path) {
        Some(FileKind::Java) => FileData::Source(Lang::Java, java::parse(src, !is_test)),
        Some(FileKind::Kotlin) => {
            let stem = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".kt");
            FileData::Source(Lang::Kotlin, kotlin::parse(src, stem, !is_test))
        }
        Some(FileKind::Xml) => mybatis::parse(src).map(FileData::Mapper).unwrap_or(FileData::Other),
        Some(FileKind::Config) => FileData::Config(config::parse(src, path.rsplit('/').next().unwrap_or(path))),
        Some(FileKind::Build) => FileData::Build(build(path, src)),
        None => FileData::Other,
    };
    FileFacts { path: path.to_string(), is_test, data }
}

/// 소스의 글과, UTF-8이 아니었는지
fn read_source(root: &Path, path: &str) -> Option<(String, bool)> {
    let b = std::fs::read(root.join(path)).ok()?;
    let code = matches!(kind_of(path), Some(FileKind::Java | FileKind::Kotlin));
    let legacy = code && std::str::from_utf8(&b).is_err();
    Some((crate::charset::text(b), legacy))
}

/// UTF-8이 아니어도(예: EUC-KR) 읽는다.
pub fn read_lossy(p: &Path) -> Option<String> {
    Some(crate::charset::text(std::fs::read(p).ok()?))
}

/// 심볼릭 링크를 푼 절대 경로. Windows가 앞에 붙이는 `\\?\`는 뗀다. `cmd.exe`와 빌드 도구가 읽지 못한다.
pub fn canonical(p: &Path) -> std::io::Result<PathBuf> {
    let c = p.canonicalize()?;
    let plain = c.to_str().and_then(|s| s.strip_prefix(r"\\?\")).filter(|s| s.as_bytes().get(1) == Some(&b':'));
    Ok(plain.map(PathBuf::from).unwrap_or(c))
}

impl Project {
    pub fn open(root: &Path) -> std::io::Result<Self> {
        let root = canonical(root)?;
        let mut found = Found::default();
        walk(&root, &root, false, &mut found)?;
        let Found { mut paths, skipped, mut others } = found;
        paths.sort();
        others.sort();
        let next = AtomicUsize::new(0);
        let legacy = AtomicBool::new(false);
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).min(8);
        let mut files: Vec<Arc<FileFacts>> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..threads)
                .map(|_| {
                    s.spawn(|| {
                        let mut out = vec![];
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some(p) = paths.get(i) else { break };
                            if let Some((src, old)) = read_source(&root, p) {
                                legacy.fetch_or(old, Ordering::Relaxed);
                                out.push(Arc::new(parse_file(p, &src)));
                            }
                        }
                        out
                    })
                })
                .collect();
            hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
        });
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Self { root, files, skipped, others, legacy: legacy.into_inner() })
    }

    /// 바뀐 파일만 다시 읽는다. 지워진 파일은 뺀다.
    pub fn refresh(&mut self, paths: &[String]) {
        for p in paths {
            self.files.retain(|f| f.path != *p);
            let full = self.root.join(p);
            let Some(m) = full.symlink_metadata().ok().filter(|m| m.is_file()) else {
                self.others.retain(|o| o != p);
                continue;
            };
            if kind_of(p).is_none() {
                if let Err(i) = self.others.binary_search(p)
                    && !is_litter(p.rsplit('/').next().unwrap_or(p))
                {
                    self.others.insert(i, p.clone());
                }
            } else if m.len() <= MAX_FILE
                && let Some((src, old)) = read_source(&self.root, p)
            {
                self.legacy |= old;
                self.files.push(Arc::new(parse_file(p, &src)));
            }
        }
        self.files.sort_by(|a, b| a.path.cmp(&b.path));
    }

    /// 모듈의 폴더. 루트 모듈은 이름이 비어 있다.
    pub fn dir_of(&self, module: &str) -> PathBuf {
        if module.is_empty() { self.root.clone() } else { self.root.join(module) }
    }

    pub fn boot_version(&self) -> Option<String> {
        self.files.iter().find_map(|f| match &f.data {
            FileData::Build(b) => b.boot_version.clone(),
            _ => None,
        })
    }

    pub fn modules(&self) -> Vec<String> {
        let mut m: Vec<_> = self
            .files
            .iter()
            .filter(|f| matches!(f.data, FileData::Source(..)))
            .map(|f| module_of(&f.path).to_string())
            .collect();
        m.sort();
        m.dedup();
        m
    }
}

#[derive(Default)]
struct Found {
    paths: Vec<String>,
    skipped: Vec<String>,
    others: Vec<String>,
}

fn walk(root: &Path, dir: &Path, in_src: bool, out: &mut Found) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let Ok(e) = e else { continue };
        let Ok(t) = e.file_type() else { continue };
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        // 심볼릭 링크는 프로젝트 밖으로 나가거나 순환할 수 있어 따라가지 않는다.
        if t.is_dir() {
            if !name.starts_with('.') && !is_output(name, in_src) {
                let _ = walk(root, &e.path(), in_src || name == "src", out);
            }
        } else if t.is_file() && !is_litter(name) {
            let rel = e.path().strip_prefix(root).unwrap_or(&e.path()).to_string_lossy().replace('\\', "/");
            if kind_of(name).is_none() {
                out.others.push(rel);
            } else if e.metadata().map(|m| m.len()).unwrap_or(0) > MAX_FILE {
                out.skipped.push(rel);
            } else {
                out.paths.push(rel);
            }
        }
    }
    Ok(())
}

/// 빌드 파일을 실행하지 않고 글자로만 읽는다.
fn build(path: &str, src: &str) -> BuildFacts {
    let mut b = BuildFacts::default();
    if path.ends_with("pom.xml") {
        pom(src, &mut b);
        return b;
    }
    if path.ends_with("gradle.properties") || path.ends_with(".toml") {
        for l in src.lines().map(str::trim).filter(|l| !l.starts_with(['#', '['])) {
            if let Some((k, v)) = l.split_once('=') {
                b.deps.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
            }
        }
        return b;
    }
    for l in src.lines().map(str::trim).filter(|l| !l.starts_with("//")) {
        let q: Vec<&str> = l.split(['\'', '"']).collect();
        // id 'org.springframework.boot' version '3.2.0'
        if l.starts_with("id") && q.len() >= 2 {
            let v = if l.contains("version") && q.len() >= 4 { q[3] } else { "" };
            if q[1] == "org.springframework.boot" && !v.is_empty() {
                b.boot_version = Some(v.to_string());
            }
            b.deps.insert(q[1].to_string(), v.to_string());
        } else if let Some(c) = q.get(1).filter(|c| c.contains(':') && !c.contains(' ')) {
            let p: Vec<&str> = c.splitn(3, ':').collect();
            // project(":core") 같은 모듈 참조는 이름이 빈 채로 시작한다.
            let key = if p[0].is_empty() { c.to_string() } else { format!("{}:{}", p[0], p[1]) };
            b.deps.insert(key, p.get(2).unwrap_or(&"").to_string());
        } else if let Some(i) = l.find("libs.") {
            let end = l[i..].find([')', ' ', ',']).map(|e| i + e).unwrap_or(l.len());
            b.deps.insert(l[i..end].to_string(), String::new());
        }
    }
    b
}

fn pom(src: &str, b: &mut BuildFacts) {
    use quick_xml::{events::Event, reader::Reader};
    let mut r = Reader::from_str(src);
    let mut stack: Vec<String> = vec![];
    let (mut g, mut a, mut v) = (String::new(), String::new(), String::new());
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                let n = e.name().as_ref().to_string();
                if matches!(n.as_str(), "dependency" | "parent" | "plugin") {
                    (g, a, v) = Default::default();
                }
                stack.push(n);
            }
            Ok(Event::Text(t)) => {
                let s = t.xml10_content().trim().to_string();
                let up = stack.len().checked_sub(2).map(|i| stack[i].as_str());
                if s.is_empty() || !matches!(up, Some("dependency" | "parent" | "plugin")) {
                    continue;
                }
                match stack.last().map(String::as_str) {
                    Some("groupId") => g = s,
                    Some("artifactId") => a = s,
                    Some("version") => v = s,
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let n = e.name().as_ref().to_string();
                if matches!(n.as_str(), "dependency" | "parent" | "plugin") && !a.is_empty() {
                    if a == "spring-boot-starter-parent" || a == "spring-boot-dependencies" {
                        b.boot_version = Some(v.clone());
                    }
                    b.deps.insert(format!("{g}:{a}"), v.clone());
                }
                stack.pop();
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert!(is_test("a/src/test/java/X.java") && is_test("src/integrationTest/X.java"));
        assert!(!is_test("src/main/java/test/X.java"));
        assert_eq!(module_of("core/api/src/main/java/A.java"), "core/api");
        assert_eq!(module_of("src/main/java/A.java"), "");
        assert_eq!(kind_of("src/main/resources/application-dev.yml"), Some(FileKind::Config));
        assert_eq!(kind_of("README.md"), None);
    }

    #[test]
    fn lists_every_file_but_not_build_output() {
        let d = tempfile::tempdir().unwrap();
        let put = |p: &str| {
            let f = d.path().join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "x").unwrap();
        };
        let shown = ["README.md", "docs/a.png", "src/main/java/a/build/A.java", "src/main/resources/static/app.js"];
        let hidden = ["build/x.txt", ".git/HEAD", "node_modules/x/i.js", "src/main/web/node_modules/i.js", ".DS_Store"];
        shown.iter().chain(&hidden).for_each(|p| put(p));
        let mut p = Project::open(d.path()).unwrap();
        assert_eq!(p.others, ["README.md", "docs/a.png", "src/main/resources/static/app.js"]);
        assert_eq!(p.files.len(), 1);
        put("docs/b.svg");
        std::fs::remove_file(d.path().join("README.md")).unwrap();
        let changed = ["docs/b.svg", "docs/a.png", "README.md", "docs/Thumbs.db"].map(String::from);
        put("docs/Thumbs.db");
        p.refresh(&changed);
        assert_eq!(p.others, ["docs/a.png", "docs/b.svg", "src/main/resources/static/app.js"]);
    }

    #[test]
    fn reads_build_files() {
        let g = build(
            "build.gradle.kts",
            "plugins {\n id(\"org.springframework.boot\") version \"3.4.1\"\n}\ndependencies {\n implementation(\"a.b:c:1.0\")\n implementation(project(\":core\"))\n implementation(libs.spring.web)\n // implementation(\"x:y:1\")\n}",
        );
        assert_eq!(g.boot_version.as_deref(), Some("3.4.1"));
        assert_eq!(g.deps["a.b:c"], "1.0");
        assert!(g.deps.contains_key(":core") && g.deps.contains_key("libs.spring.web") && !g.deps.contains_key("x:y"));
        let p = build(
            "pom.xml",
            "<project><parent><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-parent</artifactId><version>3.1.0</version></parent><dependencies><dependency><groupId>g</groupId><artifactId>a</artifactId></dependency></dependencies></project>",
        );
        assert_eq!(p.boot_version.as_deref(), Some("3.1.0"));
        assert!(p.deps.contains_key("g:a"));
    }
}
