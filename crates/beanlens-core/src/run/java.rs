//! 이 프로젝트가 어떤 자바를 쓰는지 적힌 곳을 찾는다. 파일만 읽고 빌드 도구는 부르지 않는다.
//!
//! 빌드 파일 → 도구 버전 파일 → IntelliJ → Eclipse 순서로 보고, 먼저 나온 것을 믿는다.

use super::launch::Build;
use super::{files_in, read_small, xml};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 어디엔가 적힌 자바 버전
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub major: u32,
    /// 적혀 있는 파일의 이름
    pub from: String,
}

/// IDE가 이 프로젝트에 쓰는 자바
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdeJava {
    /// IDE에 등록된 이름. 먼저 볼 것부터
    pub names: Vec<String>,
    pub written: Option<Written>,
}

/// `1.8.0_202` → 8, `17.0.9` → 17, `VERSION_1_8` → 8, `corretto-17` → 17, `JavaSE-1.8` → 8
pub fn major(v: &str) -> Option<u32> {
    let mut n = v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse::<u32>().ok());
    match n.next()?? {
        1 => n.next()?,
        x => Some(x),
    }
    .filter(|m| (5..100).contains(m))
}

fn text(f: &Path) -> String {
    read_small(f).unwrap_or_default()
}

fn name(f: &Path) -> String {
    f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

// ── 빌드 파일 ───────────────────────────────────────────────

pub(super) fn in_build(b: &Build) -> Option<Written> {
    if b.gradle { gradle(b) } else { maven(b) }
}

/// 빌드 스크립트에서 이름으로 찾을 수 있는 값들
#[derive(Default)]
struct Values(BTreeMap<String, String>);

impl Values {
    fn read(b: &Build, scripts: &[(PathBuf, String)]) -> Self {
        let mut v = Self::default();
        for (_, t) in scripts {
            v.script(t);
        }
        for f in [b.root.join("gradle.properties"), b.module.join("gradle.properties")] {
            for (k, x) in text(&f).lines().filter_map(|l| l.split_once('=')) {
                v.0.insert(k.trim().to_string(), x.trim().to_string());
            }
        }
        // `java = "17"` 또는 `java-version = { strictly = "17" }`. 스크립트에서는 `libs.versions.java.version`으로 부른다.
        for l in text(&b.root.join("gradle/libs.versions.toml")).lines() {
            if let Some((k, x)) = l.split_once('=') {
                let k = k.trim().trim_matches('"').replace(['-', '_'], ".");
                v.0.insert(format!("libs.versions.{k}"), x.trim().to_string());
            }
        }
        v
    }

    /// `def javaVersion = 17`, `val javaVersion by extra("17")`, `ext.javaVersion = '17'`, `set("javaVersion", 17)`
    fn script(&mut self, t: &str) {
        for l in t.lines().map(str::trim).filter(|l| !comment(l)) {
            let pair = match l.split_once("set(\"") {
                Some((_, r)) => r.split_once("\","),
                None => l.split_once('=').or_else(|| l.split_once(" by ")),
            };
            let Some((k, x)) = pair else { continue };
            let k = k.trim().trim_end_matches(['\"', ']', '\'']);
            let k = k.rsplit([' ', '.', '"', '\'', '[']).next().unwrap_or(k);
            let short = k.to_lowercase();
            if (short.contains("java") || short.contains("jdk") || short.contains("jvm")) && major(x).is_some() {
                self.0.entry(k.to_string()).or_insert_with(|| x.trim().to_string());
            }
        }
    }

    /// 숫자가 바로 적혀 있으면 그것, 아니면 이름을 따라간다.
    fn number(&self, expr: &str) -> Option<u32> {
        if let Some(n) = major(expr) {
            return Some(n);
        }
        let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '-');
        expr.split(|c| !word(c)).filter(|w| !w.is_empty()).find_map(|w| {
            let w = w.trim_end_matches(".get").trim_end_matches(".asProvider");
            let last = w.rsplit('.').next().unwrap_or(w);
            [w, last].iter().find_map(|k| self.0.get(*k)).and_then(|x| major(x))
        })
    }
}

fn comment(l: &str) -> bool {
    l.starts_with("//") || l.starts_with('*') || l.starts_with("/*")
}

fn gradle(b: &Build) -> Option<Written> {
    let mut files = vec![];
    for d in [&b.module, &b.root] {
        files.extend(["build.gradle", "build.gradle.kts"].map(|n| d.join(n)));
    }
    // 버전을 한곳에 모아 두는 자리들
    for d in ["gradle", "buildSrc", "build-logic", "buildLogic", "build-conventions"] {
        scripts_under(&b.root.join(d), 6, &mut files);
    }
    let mut seen = std::collections::BTreeSet::new();
    let scripts: Vec<(PathBuf, String)> =
        files.into_iter().filter(|f| f.is_file() && seen.insert(f.clone())).map(|f| (f.clone(), text(&f))).collect();
    let values = Values::read(b, &scripts);
    scripts.iter().find_map(|(f, t)| Some(Written { major: gradle_java(t, &values)?, from: name(f) }))
}

fn scripts_under(d: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth == 0 || out.len() > 60 {
        return;
    }
    let mut all: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().collect();
    all.sort_by_key(|e| e.file_name());
    for e in all {
        let n = e.file_name().to_string_lossy().into_owned();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            if !matches!(n.as_str(), "build" | ".gradle" | "wrapper") {
                scripts_under(&e.path(), depth - 1, out);
            }
        } else if [".gradle", ".gradle.kts", ".kt", ".groovy"].iter().any(|x| n.ends_with(x)) {
            out.push(e.path());
        }
    }
}

fn gradle_java(t: &str, v: &Values) -> Option<u32> {
    let lines = || t.lines().map(str::trim).filter(|l| !comment(l));
    [
        "JavaLanguageVersion.of",
        "jvmToolchain",
        "options.release",
        "sourceCompatibility",
        "targetCompatibility",
        "jvmTarget",
    ]
    .iter()
    .find_map(|k| lines().find_map(|l| v.number(l.split_once(k)?.1)))
}

/// 모듈의 pom에서 부모 pom으로 올라가며 찾는다.
fn maven(b: &Build) -> Option<Written> {
    let mut poms: Vec<(PathBuf, String)> = vec![];
    let mut next = Some(b.module.join("pom.xml"));
    while let Some(f) = next.take().filter(|f| f.is_file() && poms.len() < 8 && !poms.iter().any(|(p, _)| p == f)) {
        let t = without_comments(&text(&f));
        let parent = t.split_once("<parent>").and_then(|(_, r)| Some(r.split_once("</parent>")?.0.to_string()));
        if let Some(p) = parent {
            let rel = tag(&p, "relativePath").unwrap_or("../pom.xml").to_string();
            let dir = f.parent().unwrap_or(&b.root);
            let up = crate::project::canonical(&dir.join(&rel)).unwrap_or_else(|_| dir.join(&rel));
            next = Some(if up.is_dir() { up.join("pom.xml") } else { up });
        }
        poms.push((f, t));
    }
    let root = b.root.join("pom.xml");
    if root.is_file() && !poms.iter().any(|(p, _)| *p == root) {
        poms.push((root.clone(), without_comments(&text(&root))));
    }
    let value = |v: &str| -> Option<u32> {
        let mut v = v.trim().to_string();
        // `${java.version}`은 어느 pom에든 적힐 수 있다.
        for _ in 0..4 {
            let Some(k) = v.strip_prefix("${").and_then(|k| k.strip_suffix('}')) else { break };
            v = poms.iter().find_map(|(_, t)| tag(t, k))?.trim().to_string();
        }
        major(&v)
    };
    let keys = [
        "maven.compiler.release",
        "java.version",
        "maven.compiler.source",
        "jdk.version",
        "java-version",
        "release",
        "source",
        "target",
    ];
    poms.iter().find_map(|(f, t)| keys.iter().find_map(|k| Some(Written { major: value(tag(t, k)?)?, from: name(f) })))
}

fn tag<'a>(t: &'a str, k: &str) -> Option<&'a str> {
    t.split_once(&format!("<{k}>"))?.1.split_once("</").map(|x| x.0.trim())
}

pub(super) fn without_comments(t: &str) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some((a, b)) = rest.split_once("<!--") {
        out.push_str(a);
        rest = b.split_once("-->").map(|x| x.1).unwrap_or("");
    }
    out + rest
}

// ── 도구 버전 파일 ──────────────────────────────────────────

/// `.java-version`, `.sdkmanrc`, `.tool-versions`, `mise.toml`
pub(super) fn in_tool_files(dirs: &[&Path]) -> Option<Written> {
    dirs.iter().find_map(|d| {
        [".java-version", ".sdkmanrc", ".tool-versions", "mise.toml", ".mise.toml"].iter().find_map(|n| {
            let t = text(&d.join(n));
            let line = t.lines().map(str::trim).filter(|l| !l.starts_with('#')).find_map(|l| match *n {
                ".java-version" => (!l.is_empty()).then_some(l),
                _ => l.strip_prefix("java").filter(|r| r.starts_with([' ', '=', '\t'])),
            })?;
            Some(Written { major: major(line)?, from: n.to_string() })
        })
    })
}

// ── IDE ─────────────────────────────────────────────────────

/// `.idea`가 있는 폴더. 모듈만 열었거나 여러 프로젝트가 든 폴더를 열어도 찾는다.
pub(super) fn idea_dir(module: &Path, root: &Path) -> Option<PathBuf> {
    let home = PathBuf::from(super::intellij::home());
    let is = |d: &&Path| {
        let i = d.join(".idea");
        ["misc.xml", "workspace.xml", "gradle.xml", "modules.xml"].iter().any(|f| i.join(f).is_file())
    };
    let near = module.ancestors().take_while(|d| d.starts_with(root)).find(is);
    near.or_else(|| root.ancestors().skip(1).take(3).take_while(|d| **d != *home).find(is)).map(Path::to_path_buf)
}

pub(super) fn in_intellij(b: Option<&Build>, module: &Path, root: &Path) -> IdeJava {
    let mut out = IdeJava::default();
    let Some(dir) = idea_dir(module, root) else { return out };
    let idea = |f: &str| read_small(&dir.join(".idea").join(f)).as_deref().and_then(xml::parse);
    let set = |w: &mut Option<Written>, v: Option<&str>, from: &str| {
        if w.is_none()
            && let Some(major) = v.and_then(major)
        {
            *w = Some(Written { major, from: from.into() });
        }
    };
    if b.is_some_and(|b| b.gradle)
        && let Some(x) = idea("gradle.xml")
    {
        out.names.extend(gradle_jvm(&x));
    }
    // 모듈에 따로 정한 것
    for f in files_in(module, ".iml") {
        let Some(x) = read_small(&f).as_deref().and_then(xml::parse) else { continue };
        for c in x.all("component") {
            set(&mut out.written, c.attr("LANGUAGE_LEVEL"), &name(&f));
            out.names.extend(c.all("orderEntry").filter_map(|o| o.attr("jdkName")).map(str::to_string));
        }
    }
    if let Some(x) = idea("misc.xml") {
        for c in x.all("component") {
            out.names.extend(c.attr("project-jdk-name").filter(|n| !n.is_empty()).map(str::to_string));
            set(&mut out.written, c.attr("languageLevel"), "misc.xml");
        }
    }
    if let Some(x) = idea("compiler.xml") {
        let mut v = vec![];
        x.find("bytecodeTargetLevel", &mut v);
        set(&mut out.written, v.first().and_then(|t| t.attr("target")), "compiler.xml");
    }
    // 이 컴퓨터에 등록되지 않은 이름이어도 `corretto-17`에서 버전은 알 수 있다.
    let named = out.names.iter().find_map(|n| major(n));
    if let Some(major) = named.filter(|_| out.written.is_none()) {
        out.written = Some(Written { major, from: "misc.xml".into() });
    }
    out
}

/// `<option name="gradleJvm" value="corretto-17"/>`. `#JAVA_HOME` 같은 것은 이름이 아니다.
fn gradle_jvm(x: &xml::El) -> Option<String> {
    if let Some(v) = x.option("gradleJvm") {
        return Some(v.to_string()).filter(|v| !v.starts_with('#'));
    }
    x.children.iter().find_map(gradle_jvm)
}

const CONTAINER: &str = "org.eclipse.jdt.launching.JRE_CONTAINER";

/// `…JRE_CONTAINER/…StandardVMType/JavaSE-17` → `JavaSE-17`. 이름이 없으면 작업 공간의 기본 JRE다.
pub(super) fn container(path: &str) -> Option<Option<String>> {
    let rest = path.strip_prefix(CONTAINER)?;
    let last = rest.trim_matches('/').rsplit('/').next().unwrap_or("");
    Some((!last.is_empty()).then(|| last.replace("%2F", "/")))
}

/// 작업 공간의 기본 JRE를 가리키는 이름
pub const DEFAULT_JRE: &str = "Eclipse 기본 JRE";

pub(super) fn in_eclipse(dirs: &[&Path]) -> IdeJava {
    let mut out = IdeJava::default();
    for d in dirs {
        if let Some(x) = read_small(&d.join(".classpath")).as_deref().and_then(xml::parse) {
            for e in x.all("classpathentry").filter(|e| e.attr("kind") == Some("con")) {
                let Some(name) = e.attr("path").and_then(container) else { continue };
                let name = name.unwrap_or_else(|| DEFAULT_JRE.into());
                if out.written.is_none()
                    && let Some(major) = major(&name)
                {
                    out.written = Some(Written { major, from: ".classpath".into() });
                }
                out.names.push(name);
            }
        }
        if out.written.is_none() {
            let prefs = text(&d.join(".settings/org.eclipse.jdt.core.prefs"));
            let get = |k: &str| prefs.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('='));
            let v = ["release.version", "source", "compliance"]
                .iter()
                .find_map(|k| major(get(&format!("org.eclipse.jdt.core.compiler.{k}"))?));
            out.written = v.map(|major| Written { major, from: "org.eclipse.jdt.core.prefs".into() });
        }
        if out.written.is_none() {
            let f = ".settings/org.eclipse.wst.common.project.facet.core.xml";
            let x = read_small(&d.join(f)).as_deref().and_then(xml::parse);
            let v = x.and_then(|x| {
                let mut all = x.all("installed").filter(|i| matches!(i.attr("facet"), Some("java" | "jst.java")));
                major(all.next()?.attr("version")?)
            });
            out.written =
                v.map(|major| Written { major, from: "org.eclipse.wst.common.project.facet.core.xml".into() });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(d: &Path, files: &[(&str, &str)]) {
        for (f, t) in files {
            let f = d.join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        }
    }

    fn of(files: &[(&str, &str)], module: &str) -> Option<(u32, String)> {
        let t = tempfile::tempdir().unwrap();
        put(t.path(), files);
        let root = crate::project::canonical(t.path()).unwrap();
        let b = Build::of(&root.join(module)).unwrap();
        in_build(&b).map(|w| (w.major, w.from))
    }

    #[test]
    fn reads_numbers() {
        assert_eq!(major("1.8.0_202"), Some(8));
        assert_eq!(major("21.0.13.1"), Some(21));
        assert_eq!(major("JavaSE-1.8"), Some(8));
        assert_eq!(major("corretto-17 (2)"), Some(17));
        assert_eq!(major("JDK_1_8"), Some(8));
        assert_eq!(major("latest"), None);
    }

    #[test]
    fn gradle_versions_written_in_many_ways() {
        let g = |t: &str| of(&[("build.gradle", t)], "").map(|x| x.0);
        assert_eq!(g("java {\n  toolchain { languageVersion = JavaLanguageVersion.of(21) }\n}"), Some(21));
        assert_eq!(g("sourceCompatibility = JavaVersion.VERSION_1_8"), Some(8));
        assert_eq!(g("// sourceCompatibility = 8\nsourceCompatibility = '17'"), Some(17));
        assert_eq!(g("kotlin { jvmToolchain(17) }"), Some(17));
        assert_eq!(g("ext {\n  javaVersion = '17'\n}\nsourceCompatibility = javaVersion"), Some(17));
        assert_eq!(g("def jdk = 11\njava { sourceCompatibility = JavaVersion.toVersion(jdk) }"), Some(11));
        assert_eq!(g("dependencies { implementation 'a:b:17' }"), None);
        // 다른 파일에 적힌 값
        let props = [
            (
                "build.gradle.kts",
                "java { toolchain { languageVersion.set(JavaLanguageVersion.of(property(\"jdkVersion\").toString())) } }",
            ),
            ("gradle.properties", "jdkVersion=17\n"),
        ];
        assert_eq!(of(&props, ""), Some((17, "build.gradle.kts".into())));
        let toml = [
            ("build.gradle.kts", "kotlin { jvmToolchain(libs.versions.java.version.get().toInt()) }"),
            ("gradle/libs.versions.toml", "[versions]\njava-version = \"21\"\nspring = \"4.0.1\"\n"),
        ];
        assert_eq!(of(&toml, "").unwrap().0, 21);
        // 모듈에는 없고 공용 스크립트에만 있다.
        let conv = [
            ("settings.gradle", ""),
            ("api/build.gradle", "plugins { id 'shop.java' }"),
            (
                "buildSrc/src/main/groovy/shop.java.gradle",
                "java { toolchain { languageVersion = JavaLanguageVersion.of(17) } }",
            ),
        ];
        assert_eq!(of(&conv, "api"), Some((17, "shop.java.gradle".into())));
    }

    #[test]
    fn maven_versions_written_in_many_ways() {
        let m = |t: &str| of(&[("pom.xml", t)], "").map(|x| x.0);
        assert_eq!(m("<project><properties><java.version>17</java.version></properties></project>"), Some(17));
        assert_eq!(
            m(
                "<project><properties><jdk>1.8</jdk></properties><build><plugin><configuration><source>${jdk}</source></configuration></plugin></build></project>"
            ),
            Some(8)
        );
        assert_eq!(m("<project><!-- <java.version>8</java.version> --></project>"), None);
        let up = [
            ("pom.xml", "<project><properties><java.version>11</java.version></properties></project>"),
            ("api/pom.xml", "<project><parent><artifactId>x</artifactId></parent></project>"),
        ];
        assert_eq!(of(&up, "api"), Some((11, "pom.xml".into())));
    }

    #[test]
    fn tool_version_files() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(in_tool_files(&[t.path()]), None);
        put(t.path(), &[(".tool-versions", "nodejs 22\njava temurin-17.0.9+9\n")]);
        assert_eq!(in_tool_files(&[t.path()]), Some(Written { major: 17, from: ".tool-versions".into() }));
        put(t.path(), &[(".java-version", "21\n")]);
        assert_eq!(in_tool_files(&[t.path()]).unwrap().major, 21);
    }

    #[test]
    fn ide_files() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("work");
        put(
            &root,
            &[
                (
                    "shop/.idea/misc.xml",
                    r#"<project version="4"><component name="ProjectRootManager" version="2" languageLevel="JDK_17" project-jdk-name="corretto-17" project-jdk-type="JavaSDK"/></project>"#,
                ),
                ("shop/api/build.gradle", ""),
                (
                    "old/.classpath",
                    r#"<classpath><classpathentry kind="con" path="org.eclipse.jdt.launching.JRE_CONTAINER/org.eclipse.jdt.internal.debug.ui.launcher.StandardVMType/JavaSE-1.8"/></classpath>"#,
                ),
                (
                    "older/.settings/org.eclipse.jdt.core.prefs",
                    "eclipse.preferences.version=1\norg.eclipse.jdt.core.compiler.compliance=11\n",
                ),
            ],
        );
        // 여러 프로젝트가 든 폴더를 열었거나, 모듈 폴더만 열었거나
        for open in ["", "shop", "shop/api"] {
            let i = in_intellij(None, &root.join("shop/api"), &root.join(open));
            assert_eq!((i.names, i.written.map(|w| w.major)), (vec!["corretto-17".to_string()], Some(17)), "{open}");
        }
        let e = in_eclipse(&[&root.join("old")]);
        assert_eq!((e.names, e.written.map(|w| w.major)), (vec!["JavaSE-1.8".to_string()], Some(8)));
        assert_eq!(in_eclipse(&[&root.join("older")]).written.map(|w| w.major), Some(11));
        assert_eq!(container("org.eclipse.jdt.launching.JRE_CONTAINER"), Some(None));
        assert_eq!(container("org.eclipse.m2e.MAVEN2_CLASSPATH_CONTAINER"), None);
    }
}
