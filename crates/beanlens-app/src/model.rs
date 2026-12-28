//! 백그라운드에서 만드는 프로젝트 상태.

use beanlens_core::git::{self, work::State};
use beanlens_core::index::Index;
use beanlens_core::project::Project;
use beanlens_core::review::{Review, review};
use beanlens_core::run::{self, RunConfigs, ide};
use notify::{EventKind, RecursiveMode, Watcher};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct Model {
    pub project: Project,
    pub index: Index,
    pub review: Result<Review, String>,
    pub configs: RunConfigs,
    /// git 저장소가 아니면 없다
    pub git: Option<Arc<State>>,
    pub took: Duration,
}

/// 다시 읽지 않고 이어서 쓸 것
#[derive(Default)]
pub struct Before {
    /// 있으면 이 파일들만 다시 읽는다
    pub project: Option<(Project, Vec<String>)>,
    /// 있으면 저장소의 상태를 다시 묻지 않는다
    pub git: Option<Option<Arc<State>>>,
}

pub fn load(root: &Path, base: &str, ide: Option<&ide::Options>, before: Before) -> Result<Model, String> {
    let t = Instant::now();
    let project = match before.project {
        Some((mut p, changed)) => {
            p.refresh(&changed);
            p
        }
        None => Project::open(root).map_err(|e| format!("{}: {e}", root.display()))?,
    };
    let index = Index::build(&project);
    let review = review(&project, &index, base);
    Ok(Model {
        git: before.git.unwrap_or_else(|| git::work::state(&project.root).map(Arc::new)),
        review,
        configs: run::find(&project, &index, ide),
        index,
        project,
        took: t.elapsed(),
    })
}

pub enum Changed {
    /// 이 파일들만 바뀌었다
    Files(Vec<String>),
    /// 폴더가 생기거나 사라져 전체를 다시 봐야 한다
    All,
    /// 커밋이나 브랜치가 바뀌었다
    Git,
}

fn ignored(rel: &Path) -> bool {
    let mut in_src = false;
    for c in rel.components() {
        let n = c.as_os_str().to_string_lossy();
        if n.starts_with('.')
            || (!in_src && matches!(&*n, "target" | "build" | "out" | "bin" | "node_modules" | "dist"))
        {
            return true;
        }
        in_src |= n == "src";
    }
    false
}

/// 프로젝트의 변화를 지켜본다. 빌드 결과 폴더는 보지 않는다.
pub fn watch(root: &Path, on: impl Fn(Changed) + Send + 'static) -> Option<notify::RecommendedWatcher> {
    let base = root.to_path_buf();
    let git_dir = git::toplevel(root).map(|t| t.join(".git")).filter(|g| g.is_dir());
    let g = git_dir.clone();
    let mut w = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
        let Ok(e) = e else { return on(Changed::All) };
        if matches!(e.kind, EventKind::Access(_)) {
            return;
        }
        let mut files = BTreeSet::new();
        let mut all = false;
        for p in &e.paths {
            if let Some(rest) = g.as_ref().and_then(|g| p.strip_prefix(g).ok()) {
                // 커밋, 전환, 되돌리기는 HEAD나 refs를 바꾼다. 잠금 파일은 무시한다.
                let n = rest.to_string_lossy();
                if (n.starts_with("refs") && !n.ends_with(".lock"))
                    || (n.ends_with("HEAD") && !n.contains(['/', '\\']) && n != "FETCH_HEAD")
                    || n == "packed-refs"
                {
                    on(Changed::Git);
                }
                continue;
            }
            let Ok(rel) = p.strip_prefix(&base) else { continue };
            if ignored(rel) {
                continue;
            }
            if p.is_dir() || (rel.extension().is_none() && !p.exists()) {
                all = true;
            } else {
                files.insert(rel.to_string_lossy().replace('\\', "/"));
            }
        }
        if all {
            on(Changed::All);
        } else if !files.is_empty() {
            on(Changed::Files(files.into_iter().collect()));
        }
    })
    .ok()?;
    // Linux는 폴더마다 등록해야 하므로 필요한 폴더만 고른다.
    if cfg!(target_os = "linux") {
        let mut work: Vec<PathBuf> = vec![root.to_path_buf()];
        while let Some(d) = work.pop() {
            let _ = w.watch(&d, RecursiveMode::NonRecursive);
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if e.file_type().is_ok_and(|t| t.is_dir()) && !p.strip_prefix(root).is_ok_and(ignored) {
                    work.push(p);
                }
            }
        }
    } else {
        let _ = w.watch(root, RecursiveMode::Recursive);
    }
    if let Some(g) = git_dir {
        let _ = w.watch(&g, RecursiveMode::NonRecursive);
        let _ = w.watch(&g.join("refs"), RecursiveMode::Recursive);
    }
    Some(w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_build_output_but_not_packages() {
        assert!(ignored(Path::new("build/classes/A.class")));
        assert!(ignored(Path::new("core/target/x")));
        assert!(ignored(Path::new(".idea/x.xml")));
        assert!(!ignored(Path::new("src/main/java/com/a/build/A.java")));
    }
}
