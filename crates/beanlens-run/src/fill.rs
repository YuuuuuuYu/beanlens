//! 빌드가 끝나야 알 수 있는 자리를 톰캣의 설정 파일에 채운다.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

/// `from`의 글에서 자리들을 채워 `to`에 적는다. 다시 적으면 톰캣이 애플리케이션을 다시 올린다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fill {
    pub from: PathBuf,
    pub to: PathBuf,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// `token`을 `target`에 만들어진 war로 바꾼다. `folder`면 옆에 펼쳐 둔 폴더를 먼저 고른다
    Built { token: String, target: PathBuf, folder: bool },
    /// `token`을 `list`에서 `W`로 시작하는 줄의 자리로 바꾼다
    Named { token: String, list: PathBuf },
    /// `token`을 `list`의 폴더와 jar를 애플리케이션에 붙이는 요소들로 바꾼다. `classes`는 목록에 더할 폴더다.
    /// `own` 안의 jar는 `copies`에 복사해서 붙인다. 톰캣이 파일을 잡고 있어도 다시 빌드할 수 있어야 한다
    Mounted { token: String, list: PathBuf, classes: Vec<PathBuf>, own: PathBuf, copies: PathBuf },
}

/// 채우지 못한 까닭
#[derive(Debug)]
pub(crate) enum Missing {
    War(PathBuf),
    File(PathBuf, std::io::Error),
}

/// 다시 빌드한 뒤에 떠 있는 톰캣의 설정을 새로 적는다.
pub fn redeploy(f: &Fill) -> Result<(), String> {
    fill(f).map_err(|e| match e {
        Missing::War(at) => format!("war: {}", at.display()),
        Missing::File(at, e) => format!("{}: {e}", at.display()),
    })
}

pub(crate) fn fill(f: &Fill) -> Result<(), Missing> {
    let failed = |p: &Path| {
        let p = p.to_path_buf();
        move |e| Missing::File(p, e)
    };
    let mut text = std::fs::read_to_string(&f.from).map_err(failed(&f.from))?;
    for part in &f.parts {
        let (token, value) = match part {
            Part::Built { token, target, folder } => {
                let app = built(target, *folder).ok_or_else(|| Missing::War(target.clone()))?;
                (token, escape(&app.to_string_lossy()))
            }
            Part::Named { token, list } => {
                let t = std::fs::read_to_string(list).map_err(failed(list))?;
                let app = t.lines().find_map(|l| l.strip_prefix("W\t")).filter(|p| Path::new(p).exists());
                (token, escape(app.ok_or_else(|| Missing::War(list.clone()))?))
            }
            Part::Mounted { token, list, classes, own, copies } => {
                let t = std::fs::read_to_string(list).map_err(failed(list))?;
                let mut all = classes.clone();
                for line in t.lines() {
                    // Gradle의 목록은 한 줄에 하나씩, Maven의 것은 클래스패스 한 줄이다.
                    match line.split_once('\t') {
                        Some(("D" | "J", p)) => all.push(p.into()),
                        _ => all.extend(std::env::split_paths(line.trim()).filter(|p| !p.as_os_str().is_empty())),
                    }
                }
                (token, mounts(&all, own, copies).map_err(failed(copies))?)
            }
        };
        text = text.replace(token, &value);
    }
    if let Some(d) = f.to.parent() {
        std::fs::create_dir_all(d).map_err(failed(d))?;
    }
    std::fs::write(&f.to, text).map_err(failed(&f.to))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// 폴더는 `WEB-INF/classes`에, jar는 `WEB-INF/lib`에 붙인다. 없는 것을 적으면 톰캣이 애플리케이션을 띄우지 않는다.
fn mounts(all: &[PathBuf], own: &Path, copies: &Path) -> std::io::Result<String> {
    let mut out = String::new();
    let mut seen: Vec<&PathBuf> = vec![];
    let mut names: Vec<String> = vec![];
    for p in all {
        if seen.contains(&p) {
            continue;
        }
        seen.push(p);
        if p.is_dir() {
            out.push_str(&format!(
                "<PreResources className=\"org.apache.catalina.webresources.DirResourceSet\" base=\"{}\" webAppMount=\"/WEB-INF/classes\"/>\n",
                escape(&p.to_string_lossy())
            ));
        } else if p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jar")) {
            let file = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // 이름이 같은 jar가 여럿일 수 있다.
            let mut name = file.clone();
            let mut n = 1;
            while names.contains(&name) {
                n += 1;
                name = format!("{n}-{file}");
            }
            let at = if p.starts_with(own) { copy(p, copies)? } else { p.clone() };
            out.push_str(&format!(
                "<PostResources className=\"org.apache.catalina.webresources.FileResourceSet\" base=\"{}\" webAppMount=\"/WEB-INF/lib/{}\"/>\n",
                escape(&at.to_string_lossy()),
                escape(&name)
            ));
            names.push(name);
        }
    }
    Ok(out)
}

/// 내용이 다르면 다른 폴더에 복사한다. 톰캣이 앞의 것을 잡고 있어도 덮어쓸 일이 없다.
fn copy(jar: &Path, to: &Path) -> std::io::Result<PathBuf> {
    let data = std::fs::read(jar)?;
    let mut h = DefaultHasher::new();
    (jar, &data).hash(&mut h);
    let dir = to.join(format!("{:016x}", h.finish()));
    let out = dir.join(jar.file_name().unwrap_or_default());
    if !out.is_file() {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&out, data)?;
    }
    Ok(out)
}

/// 방금 만든 웹 애플리케이션. Maven은 war 옆에 같은 이름의 폴더로도 펼쳐 둔다. 이름을 바꾸기 전에 만든 것이
/// 남아 있을 수 있어 가장 새것을 고른다.
fn built(target: &Path, folder: bool) -> Option<PathBuf> {
    let all = || std::fs::read_dir(target).into_iter().flatten().flatten().map(|e| e.path());
    let time = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let is_web = |p: &PathBuf| p.join("WEB-INF").is_dir();
    let war = all().filter(|p| p.extension().is_some_and(|e| e == "war")).max_by_key(time);
    if !folder {
        return war;
    }
    let open = war.as_ref().map(|w| w.with_extension("")).filter(is_web);
    open.or(war).or_else(|| all().filter(is_web).max_by_key(|p| time(&p.join("WEB-INF"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_the_folders_and_jars_of_the_list() {
        let d = tempfile::tempdir().unwrap();
        let at = |p: &str| d.path().join(p);
        std::fs::create_dir_all(at("app/classes")).unwrap();
        std::fs::create_dir_all(at("repo")).unwrap();
        std::fs::write(at("app/a&b.jar"), "one").unwrap();
        std::fs::write(at("repo/a&b.jar"), "two").unwrap();
        std::fs::write(at("list"), format!("D\t{}\nJ\t{}\n", at("app/classes").display(), at("app/a&b.jar").display()))
            .unwrap();
        let maven = std::env::join_paths([at("repo/a&b.jar"), at("repo/gone.jar")]).unwrap();
        std::fs::write(at("maven"), maven.to_string_lossy().as_ref()).unwrap();
        std::fs::write(at("from"), "<a>@one@</a><b>@two@</b>").unwrap();
        let part = |token: &str, list: &str| Part::Mounted {
            token: token.into(),
            list: at(list),
            classes: vec![],
            own: at("app"),
            copies: at("copies"),
        };
        let f =
            Fill { from: at("from"), to: at("conf/x.xml"), parts: vec![part("@one@", "list"), part("@two@", "maven")] };
        fill(&f).unwrap();
        let out = std::fs::read_to_string(at("conf/x.xml")).unwrap();
        assert!(out.contains("webAppMount=\"/WEB-INF/classes\""), "{out}");
        // 프로젝트 안의 jar는 복사본을, 밖의 것은 그대로 붙인다.
        assert!(out.contains(&escape(&at("copies").to_string_lossy())), "{out}");
        assert!(out.contains(&escape(&at("repo/a&b.jar").to_string_lossy())), "{out}");
        assert!(!out.contains("gone.jar") && out.contains("a&amp;b.jar"), "{out}");
    }

    #[test]
    fn picks_the_war_or_the_folder_beside_it() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("web/WEB-INF")).unwrap();
        std::fs::write(d.path().join("web.war"), "w").unwrap();
        assert_eq!(built(d.path(), true), Some(d.path().join("web")));
        assert_eq!(built(d.path(), false), Some(d.path().join("web.war")));
        assert_eq!(built(&d.path().join("none"), true), None);
    }
}
