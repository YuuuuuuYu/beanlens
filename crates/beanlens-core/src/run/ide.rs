//! 이 프로젝트를 IntelliJ나 Eclipse에서 연 흔적을 찾아, 가져올 수 있는 설정을 모은다.
//!
//! 찾기만 하고 아무것도 바꾸지 않는다. 무엇을 쓸지는 사용자가 고른다.

use super::jdk::{Jdk, Machine};
use super::launch::{Launch, Tool};
use super::xml::{self, El};
use super::{Origin, RunConfigs, eclipse, intellij, java, read_small, split_args, workspace};
use crate::keymap;
use crate::project::Project;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ide {
    IntelliJ,
    Eclipse,
}

impl Ide {
    pub fn label(self) -> &'static str {
        match self {
            Ide::IntelliJ => "IntelliJ",
            Ide::Eclipse => "Eclipse",
        }
    }

    pub fn origin(self) -> Origin {
        match self {
            Ide::IntelliJ => Origin::IntelliJ,
            Ide::Eclipse => Origin::Eclipse,
        }
    }
}

/// IDE가 Gradle에 주던 설정
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GradleOptions {
    /// 래퍼 대신 쓰는 설치 폴더
    pub home: Option<PathBuf>,
    pub user_home: Option<PathBuf>,
    pub offline: bool,
    pub vm: Vec<String>,
}

/// IDE가 Maven에 주던 설정
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MavenOptions {
    pub home: Option<PathBuf>,
    pub settings: Option<PathBuf>,
    pub repository: Option<PathBuf>,
    pub offline: bool,
    pub profiles: Vec<String>,
    pub vm: Vec<String>,
}

/// 사용자가 고른 것. 프로젝트마다 기억한다
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Options {
    pub ide: Ide,
    /// 이 IDE의 실행 구성을 쓴다
    #[serde(default)]
    pub configs: bool,
    #[serde(default)]
    pub gradle: Option<GradleOptions>,
    #[serde(default)]
    pub maven: Option<MavenOptions>,
    /// UTF-8이 아닌 소스의 인코딩
    #[serde(default)]
    pub encoding: Option<String>,
}

/// IDE가 이 프로젝트에 쓰던 자바
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaSetting {
    /// IDE에 등록된 이름이나 `Java 17`
    pub name: String,
    /// 이 컴퓨터에서 찾은 것
    pub jdk: Option<Jdk>,
    pub major: Option<u32>,
}

/// IDE 하나에서 가져올 수 있는 것
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub ide: Ide,
    /// 설정을 읽은 폴더
    pub from: PathBuf,
    pub java: Option<JavaSetting>,
    pub configs: Vec<String>,
    /// IDE에서 골라 두었던 실행 구성
    pub selected: Option<String>,
    pub gradle: Option<GradleOptions>,
    pub maven: Option<MavenOptions>,
    pub encoding: Option<String>,
}

impl Offer {
    pub fn is_empty(&self) -> bool {
        self.java.is_none()
            && self.configs.is_empty()
            && self.gradle.is_none()
            && self.maven.is_none()
            && self.encoding.is_none()
    }
}

/// 찾은 IDE마다 하나씩. 최근에 쓴 것이 먼저다.
pub fn offers(p: &Project, all: &RunConfigs, m: &Machine) -> Vec<Offer> {
    let mut out: Vec<(std::time::SystemTime, Offer)> = vec![];
    let time = |f: &Path| std::fs::metadata(f).and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::UNIX_EPOCH);
    // 여러 프로젝트가 든 폴더를 열었을 수도 있어 모듈에서부터 찾는다.
    let main = main_module(p, all);
    if let Some(d) = java::idea_dir(&main, &p.root) {
        let used = time(&d.join(".idea/workspace.xml")).max(time(&d.join(".idea/misc.xml")));
        out.push((used, from_intellij(p, all, m, &main, &d)));
    }
    let dirs = eclipse::project_dirs(p);
    let traces: Vec<&PathBuf> =
        dirs.iter().filter(|d| [".project", ".classpath", ".settings"].iter().any(|f| d.join(f).exists())).collect();
    let ws = workspace::of_projects(&dirs, &p.root);
    let shared = all.configs.iter().any(|c| c.origin == Origin::Eclipse);
    if !traces.is_empty() || shared || ws.is_some() {
        let used = traces.iter().map(|d| time(&d.join(".settings")).max(time(&d.join(".classpath")))).max();
        let used = used.unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        let from = traces.first().map(|d| d.to_path_buf()).unwrap_or_else(|| p.root.clone());
        out.push((used, from_eclipse(p, all, m, &main, from, ws.as_deref())));
    }
    out.retain(|(_, o)| !o.is_empty());
    out.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    out.into_iter().map(|(_, o)| o).collect()
}

/// 실행할 클래스가 든 모듈
fn main_module(p: &Project, all: &RunConfigs) -> PathBuf {
    let main = all.configs.iter().find_map(|c| match &c.kind {
        super::RunKind::Main(m) => super::locate(p, &m.class),
        _ => None,
    });
    p.dir_of(main.map(|f| f.module).unwrap_or(""))
}

fn setting(j: java::IdeJava, m: &Machine) -> Option<JavaSetting> {
    let major = j.written.as_ref().map(|w| w.major);
    let hit = j.names.iter().find_map(|n| Some((n.clone(), m.named.get(n)?.clone())));
    let (name, jdk) = match hit {
        Some((n, j)) => (Some(n), Some(j)),
        // 이름으로 못 찾으면 같은 버전이라도 찾는다.
        None => {
            let same = |v: u32| m.current.iter().chain(m.installed.iter().rev()).find(|j| j.major == v).cloned();
            let name = j.names.first().cloned();
            let v = name.as_deref().and_then(java::major).or(major);
            (name, v.and_then(same))
        }
    };
    let major = jdk.as_ref().map(|j| j.major).or(name.as_deref().and_then(java::major)).or(major);
    let name = name.or_else(|| major.map(|v| format!("Java {v}")))?;
    Some(JavaSetting { name, jdk, major })
}

fn configs(all: &RunConfigs, o: Origin) -> (Vec<String>, Option<String>) {
    let names = all.configs.iter().filter(|c| c.origin == o).map(|c| c.name.clone()).collect();
    let selected = all.selected.and_then(|i| all.configs.get(i)).filter(|c| c.origin == o).map(|c| c.name.clone());
    (names, selected)
}

// ── IntelliJ ────────────────────────────────────────────────

fn from_intellij(p: &Project, all: &RunConfigs, m: &Machine, main: &Path, dir: &Path) -> Offer {
    let build = super::launch::Build::of(main);
    let idea = |f: &str| read_small(&dir.join(".idea").join(f)).as_deref().and_then(xml::parse);
    let app =
        |f: &str| keymap::intellij_dirs().iter().find_map(|d| xml::parse(&read_small(&d.join("options").join(f))?));
    let ws = idea("workspace.xml");
    let path = |s: &str| PathBuf::from(intellij::plain(s, dir));
    let (names, selected) = configs(all, Origin::IntelliJ);
    let is_gradle = build.as_ref().is_some_and(|b| b.gradle);
    let gradle = is_gradle.then(|| {
        let mut o = GradleOptions::default();
        if let Some(x) = idea("gradle.xml") {
            let one = |k: &str| deep(&x, k);
            let own = one("distributionType").is_some_and(|t| t == "LOCAL");
            o.home = one("gradleHome").filter(|_| own).map(|h| path(&h)).filter(|h| h.is_dir());
            read_gradle(&x, &mut o, &path);
        }
        if let Some(x) = app("gradle.settings.xml") {
            read_gradle(&x, &mut o, &path);
        }
        o
    });
    let maven = build.as_ref().is_some_and(|b| !b.gradle).then(|| {
        let mut o = MavenOptions::default();
        for x in ws.iter().chain(&idea("misc.xml")).chain(&idea("maven.xml")) {
            let one = |k: &str| deep(x, k);
            let set = |to: &mut Option<PathBuf>, k: &str, dir: bool| {
                if to.is_none() {
                    *to = one(k).map(|v| path(&v)).filter(|f| if dir { f.is_dir() } else { f.is_file() });
                }
            };
            set(&mut o.home, "customMavenHome", true);
            set(&mut o.home, "mavenHome", true);
            set(&mut o.settings, "userSettingsFile", false);
            set(&mut o.repository, "localRepository", true);
            o.offline |= one("workOffline").as_deref() == Some("true");
            for k in ["enabledProfiles", "explicitlyEnabledProfiles"] {
                let mut v = vec![];
                deep_list(x, k, &mut v);
                v.extend(one(k).iter().flat_map(|s| s.split(',')).map(|s| s.trim().to_string()));
                v.retain(|n| !n.is_empty() && !o.profiles.contains(n));
                o.profiles.extend(v);
            }
        }
        // 래퍼도 설치된 Maven도 없으면 IntelliJ는 자기 안에 든 것을 쓴다.
        let wrapper = build.as_ref().is_some_and(|b| b.has_wrapper());
        if o.home.is_none() && !wrapper && !on_path("mvn") {
            o.home = bundled_maven();
        }
        o
    });
    Offer {
        ide: Ide::IntelliJ,
        from: dir.join(".idea"),
        java: setting(java::in_intellij(build.as_ref(), main, &p.root), m),
        configs: names,
        selected,
        gradle: gradle.filter(|o| *o != GradleOptions::default()),
        maven: maven.filter(|o| *o != MavenOptions::default()),
        encoding: idea("encodings.xml").and_then(|x| intellij_encoding(&x)),
    }
}

fn read_gradle(x: &El, o: &mut GradleOptions, path: &dyn Fn(&str) -> PathBuf) {
    if o.user_home.is_none() {
        o.user_home = deep(x, "serviceDirectoryPath").map(|v| path(&v)).filter(|d| d.is_dir());
    }
    o.offline |= ["offlineWork", "offlineMode"].iter().any(|k| deep(x, k).as_deref() == Some("true"));
    if o.vm.is_empty() {
        o.vm = split_args(&deep(x, "gradleVmOptions").unwrap_or_default(), false);
    }
}

/// 깊이에 상관없이 처음 나온 `<option name="…" value="…"/>`
fn deep(x: &El, key: &str) -> Option<String> {
    x.option(key).map(str::to_string).or_else(|| x.children.iter().find_map(|c| deep(c, key)))
}

fn deep_list(x: &El, key: &str, out: &mut Vec<String>) {
    out.extend(x.list(key));
    x.children.iter().for_each(|c| deep_list(c, key, out));
}

/// 소스의 인코딩. 프로젝트 전체에 정한 것보다 소스 폴더에 정한 것이 먼저다.
fn intellij_encoding(x: &El) -> Option<String> {
    let mut files = vec![];
    x.find("file", &mut files);
    let of = |hit: &dyn Fn(&str) -> bool| {
        files.iter().find(|f| f.attr("url").is_some_and(hit)).and_then(|f| f.attr("charset")).map(str::to_string)
    };
    of(&|u| u.contains("/src/main/java") || u.contains("/src/main/kotlin"))
        .or_else(|| of(&|u| u == "PROJECT"))
        .or_else(|| of(&|u| u.contains("/src")))
        .and_then(|c| legacy(&c))
}

/// UTF-8이면 따로 할 일이 없다.
fn legacy(charset: &str) -> Option<String> {
    crate::charset::find(charset).filter(|e| *e != encoding_rs::UTF_8).map(|e| e.name().to_string())
}

fn on_path(name: &str) -> bool {
    let exe = if cfg!(windows) { format!("{name}.cmd") } else { name.to_string() };
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|d| d.join(&exe).is_file())
}

/// 설치된 IntelliJ에 들어 있는 Maven
fn bundled_maven() -> Option<PathBuf> {
    let home = PathBuf::from(intellij::home());
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut apps: Vec<PathBuf> = vec![];
    if cfg!(windows) {
        let programs = ["ProgramFiles", "ProgramW6432"].iter().filter_map(|k| var(k)).map(|p| p.join("JetBrains"));
        apps.extend(programs.flat_map(|d| super::jdk::dirs(&d)));
        if let Some(l) = var("LOCALAPPDATA") {
            apps.extend(super::jdk::dirs(&l.join("Programs")));
            apps.extend(super::jdk::dirs(&l.join("JetBrains/Toolbox/apps")));
        }
    } else if cfg!(target_os = "macos") {
        let bundles = super::jdk::dirs(Path::new("/Applications"))
            .into_iter()
            .chain(super::jdk::dirs(&home.join("Applications")));
        apps.extend(bundles.map(|d| d.join("Contents")));
    } else {
        apps.extend(["/opt", "/snap"].iter().flat_map(|d| super::jdk::dirs(Path::new(d))));
        apps.extend(super::jdk::dirs(&home.join(".local/share/JetBrains/Toolbox/apps")));
    }
    let maven = |d: &PathBuf| {
        ["maven3", "maven4"].iter().map(|v| d.join("plugins/maven/lib").join(v)).find(|m| m.join("bin").is_dir())
    };
    apps.iter().rev().find_map(maven)
}

// ── Eclipse ─────────────────────────────────────────────────

fn from_eclipse(p: &Project, all: &RunConfigs, m: &Machine, main: &Path, from: PathBuf, ws: Option<&Path>) -> Offer {
    let build = super::launch::Build::of(main);
    let is_gradle = build.as_ref().is_some_and(|b| b.gradle);
    let (names, selected) = configs(all, Origin::Eclipse);
    let text = |d: &Path, plugin: &str| read_small(&d.join(".settings").join(format!("{plugin}.prefs")));
    // 모듈의 것이 프로젝트의 것을 덮고, 없으면 작업 공간의 것을 쓴다.
    let one = |plugin: &str, key: &str| {
        let own = [main, p.root.as_path()].iter().find_map(|d| {
            let t = text(d, plugin)?;
            let v = t.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='))?;
            Some(keymap::unescape(v)).filter(|v| !v.trim().is_empty())
        });
        own.or_else(|| workspace::pref(ws?, plugin, key))
    };
    let dir = |v: String| Some(PathBuf::from(v)).filter(|d| d.is_dir());
    let mut java = java::in_eclipse(&if main == p.root { vec![main] } else { vec![main, p.root.as_path()] });
    // `JavaSE-17`은 작업 공간에 등록된 것 가운데 맞는 버전을 뜻한다.
    java.names.retain(|n| m.named.contains_key(n) || !n.starts_with("JavaSE") || java.written.is_some());
    let gradle = is_gradle.then(|| {
        const P: &str = "org.eclipse.buildship.core";
        // `GRADLE_DISTRIBUTION(LOCAL_INSTALLATION(C:/gradle-8.5))`
        let local = one(P, "connection.gradle.distribution")
            .or_else(|| one(P, "gradle.distribution"))
            .and_then(|v| Some(v.split_once("LOCAL_INSTALLATION(")?.1.trim_end_matches(')').to_string()));
        GradleOptions {
            home: local.and_then(dir),
            user_home: one(P, "gradle.user.home").and_then(dir),
            offline: one(P, "offline.mode").as_deref() == Some("true"),
            vm: split_args(&one(P, "jvm.arguments").unwrap_or_default(), true),
        }
    });
    let maven = build.as_ref().is_some_and(|b| !b.gradle).then(|| {
        const P: &str = "org.eclipse.m2e.core";
        let profiles = one(P, "activeProfiles").unwrap_or_default();
        MavenOptions {
            settings: one(P, "eclipse.m2.userSettingsFile").map(PathBuf::from).filter(|f| f.is_file()),
            offline: one(P, "eclipse.m2.offline").as_deref() == Some("true"),
            profiles: profiles.split([',', ' ']).filter(|s| !s.is_empty()).map(str::to_string).collect(),
            ..Default::default()
        }
    });
    let encoding = {
        const P: &str = "org.eclipse.core.resources";
        let own = [main, p.root.as_path()].iter().find_map(|d| {
            let t = text(d, P)?;
            let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(str::to_string);
            get("encoding//src/main/java").or_else(|| get("encoding/<project>"))
        });
        own.or_else(|| workspace::pref(ws?, P, "encoding")).and_then(|c| legacy(&c))
    };
    Offer {
        ide: Ide::Eclipse,
        from,
        java: setting(java, m),
        configs: names,
        selected,
        gradle: gradle.filter(|o| *o != GradleOptions::default()),
        maven: maven.filter(|o| *o != MavenOptions::default()),
        encoding,
    }
}

// ── 쓰기 ────────────────────────────────────────────────────

/// 고른 설정을 실행할 명령에 넣는다.
pub fn apply(l: &mut Launch, o: &Options) {
    for s in &mut l.steps {
        // `sh gradlew`처럼 셸로 부르는 래퍼는 두 칸을 쓴다.
        let program = if s.argv.first().is_some_and(|a| a == "sh") { 2 } else { 1 };
        let replace = |argv: &mut Vec<String>, home: &Path, name: &str, ext: &str| {
            let exe = home.join("bin").join(if cfg!(windows) { format!("{name}.{ext}") } else { name.into() });
            if exe.is_file() {
                argv.splice(..program.min(argv.len()), [exe.to_string_lossy().into_owned()]);
            }
        };
        // 빌드 파일에 인코딩이 있으면 그것이 진짜다. 없을 때만 IDE의 것을 알려 준다.
        if let Some(e) = &o.encoding {
            let pom = || read_small(&s.cwd.join("pom.xml")).unwrap_or_default();
            let knows =
                |t: &str| ["sourceEncoding", "<encoding>", "spring-boot-starter-parent"].iter().any(|k| t.contains(k));
            match s.tool {
                Tool::Gradle => s.env.push(("BEANLENS_ENCODING".into(), e.clone())),
                Tool::Maven if !knows(&pom()) => s.argv.push(format!("-Dproject.build.sourceEncoding={e}")),
                _ => {}
            }
        }
        match (s.tool, &o.gradle, &o.maven) {
            (Tool::Gradle, Some(g), _) => {
                if let Some(h) = &g.home {
                    replace(&mut s.argv, h, "gradle", "bat");
                }
                if let Some(h) = &g.user_home {
                    s.env.push(("GRADLE_USER_HOME".into(), h.to_string_lossy().into_owned()));
                }
                if g.offline {
                    s.argv.push("--offline".into());
                }
                if !g.vm.is_empty() {
                    s.argv.push(format!("-Dorg.gradle.jvmargs={}", g.vm.join(" ")));
                }
            }
            (Tool::Maven, _, Some(m)) => {
                if let Some(h) = &m.home {
                    replace(&mut s.argv, h, "mvn", "cmd");
                }
                if let Some(f) = &m.settings {
                    s.argv.extend(["-s".into(), f.to_string_lossy().into_owned()]);
                }
                if let Some(d) = &m.repository {
                    s.argv.push(format!("-Dmaven.repo.local={}", d.display()));
                }
                if m.offline {
                    s.argv.push("-o".into());
                }
                // 실행 구성이 직접 정한 프로필이 먼저다.
                if !m.profiles.is_empty() && !s.argv.iter().any(|a| a.starts_with("-P")) {
                    s.argv.push(format!("-P{}", m.profiles.join(",")));
                }
                if !m.vm.is_empty() {
                    s.env.push(("MAVEN_OPTS".into(), m.vm.join(" ")));
                }
            }
            _ => {}
        }
    }
}
