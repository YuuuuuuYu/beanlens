//! 히스토리와 커밋: 진짜 git 저장소를 만들어 확인한다.
#![allow(clippy::unwrap_used)]

use beanlens_core::git::history::{self, Ref, Scope};
use beanlens_core::git::work::{self, CommitPlan, Pull};
use beanlens_core::git::{FileStatus, changed};
use std::path::{Path, PathBuf};
use std::process::Command;

struct Repo(tempfile::TempDir, PathBuf);

fn git(d: &Path, a: &[&str]) -> String {
    let o = Command::new("git").current_dir(d).args(a).output().unwrap();
    assert!(o.status.success(), "git {a:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().into()
}

fn go(d: &Path, steps: &[Vec<String>]) {
    for s in steps {
        let o = Command::new(&s[0]).current_dir(d).args(&s[1..]).output().unwrap();
        assert!(o.status.success(), "{s:?}: {}", String::from_utf8_lossy(&o.stderr));
    }
}

impl Repo {
    fn new() -> Self {
        let t = tempfile::tempdir().unwrap();
        let d = beanlens_core::project::canonical(t.path()).unwrap().join("shop");
        std::fs::create_dir_all(&d).unwrap();
        git(&d, &["init", "-q", "-b", "main"]);
        Self::setup(&d);
        Self(t, d)
    }

    fn setup(d: &Path) {
        for (k, v) in
            [("user.name", "홍길동"), ("user.email", "a@b.c"), ("core.autocrlf", "false"), ("commit.gpgsign", "false")]
        {
            git(d, &["config", k, v]);
        }
    }

    fn put(&self, f: &str, t: &str) {
        let f = self.1.join(f);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    }

    fn commit(&self, m: &str) -> String {
        git(&self.1, &["add", "-A"]);
        git(&self.1, &["commit", "-q", "-m", m]);
        git(&self.1, &["rev-parse", "HEAD"])
    }
}

fn subjects(c: &[history::Commit]) -> Vec<&str> {
    c.iter().map(|c| c.subject.as_str()).collect()
}

#[test]
fn log_follows_files_and_lines() {
    let r = Repo::new();
    assert_eq!(history::log(&r.1, &Scope::default(), 10), Err(beanlens_core::git::Error::NoCommits));
    r.put("a/Old.java", "class A {\n  int x() {\n    return 1;\n  }\n  int y() {\n    return 1;\n  }\n}\n");
    r.put("b.txt", "1\n");
    let first = r.commit("처음 | 넣음");
    git(&r.1, &["mv", "a/Old.java", "a/New.java"]);
    r.commit("이름 바꿈");
    r.put("a/New.java", "class A {\n  int x() {\n    return 1;\n  }\n  int y() {\n    return 2;\n  }\n}\n");
    r.commit("y를 고침");
    r.put("b.txt", "2\n");
    let last = r.commit("b만 고침");
    git(&r.1, &["tag", "v1"]);

    let all = history::log(&r.1, &Scope::default(), 10).unwrap();
    assert_eq!(subjects(&all), ["b만 고침", "y를 고침", "이름 바꿈", "처음 | 넣음"]);
    assert_eq!(
        (all[0].id.as_str(), all[0].author.as_str(), all[0].refs.as_slice()),
        (last.as_str(), "홍길동", &[Ref::Local("main".into()), Ref::Tag("v1".into())][..])
    );
    assert_eq!(all[0].date.len(), "2026-12-28 13:39".len());

    let file = Scope { path: Some("a/New.java".into()), ..Default::default() };
    let f = history::log(&r.1, &file, 10).unwrap();
    assert_eq!(subjects(&f), ["y를 고침", "이름 바꿈", "처음 | 넣음"]);
    assert_eq!(f[2].path.as_deref(), Some("a/Old.java"), "이름이 바뀌기 전의 경로");
    let x = Scope { lines: Some((2, 4)), ..file.clone() };
    assert_eq!(subjects(&history::log(&r.1, &x, 10).unwrap()), ["처음 | 넣음"]);
    let y = Scope { lines: Some((5, 7)), ..file };
    assert_eq!(subjects(&history::log(&r.1, &y, 10).unwrap()), ["y를 고침", "처음 | 넣음"]);
    // 합친 커밋도 빠지지 않는다.
    git(&r.1, &["switch", "-q", "-c", "side", "HEAD~1"]);
    r.put("side.txt", "1\n");
    r.commit("곁가지");
    git(&r.1, &["switch", "-q", "main"]);
    git(&r.1, &["merge", "-q", "--no-ff", "-m", "합침", "side"]);
    let merged = history::log(&r.1, &Scope::default(), 1).unwrap();
    assert_eq!((merged[0].subject.as_str(), merged[0].parents.len()), ("합침", 2));
    // 합친 커밋의 변경은 첫 부모와 견준 것이다.
    let files = history::files(&r.1, &merged[0].before(), Some(&merged[0].id)).unwrap();
    assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["side.txt"]);
    git(&r.1, &["reset", "-q", "--hard", &last]);
    // 폴더만 열어도 그 폴더의 커밋만 나온다.
    assert_eq!(history::log(&r.1.join("a"), &Scope::default(), 10).unwrap().len(), 3);
    // 옵션처럼 보이는 이름은 거절된다.
    let bad = Scope { rev: Some("--output=/tmp/x".into()), ..Default::default() };
    assert!(history::log(&r.1, &bad, 10).is_err());

    // 첫 커밋도 비교할 수 있다.
    let c = history::find(&r.1, &first[..8]).unwrap();
    let files = history::files(&r.1, &c.before(), Some(&c.id)).unwrap();
    assert_eq!(
        files.iter().map(|f| (f.status, f.path.as_str())).collect::<Vec<_>>(),
        [(FileStatus::Added, "a/Old.java"), (FileStatus::Added, "b.txt")]
    );
    let moved = history::files(&r.1, &first, Some(&last)).unwrap();
    assert_eq!(moved[0].before.as_deref(), Some("a/Old.java"));
    let (p, cut) = history::compare(&r.1, &all[1].before(), Some(&all[1].id), &[]).unwrap();
    assert!(p.contains("-    return 1;\n+    return 2;") && !cut, "{p}");
    // 지금 작업 폴더와 비교
    r.put("b.txt", "3\n");
    let (p, _) = history::compare(&r.1, &first, None, &["b.txt"]).unwrap();
    assert!(p.contains("-1\n+3") && !p.contains("New.java"), "{p}");
}

#[test]
fn blame_names_the_last_commit_of_each_line() {
    let r = Repo::new();
    r.put("a.txt", "하나\n둘\n");
    r.commit("처음");
    r.put("a.txt", "하나\n두울\n");
    r.commit("둘을 고침");
    r.put("a.txt", "하나\n두울\n셋\n");
    let b = history::blame(&r.1, "a.txt").unwrap();
    let at = |n| b.at(n).map(|c| c.subject.as_str());
    assert_eq!([at(0), at(1), at(2), at(9)], [Some("처음"), Some("둘을 고침"), None, None]);
    assert_eq!(b.at(1).unwrap().author, "홍길동");
}

#[test]
fn commits_only_what_was_chosen() {
    let r = Repo::new();
    let work = r.0.path().join("work dir");
    for f in ["a.txt", "b.txt", "gone.txt"] {
        r.put(f, "1\n");
    }
    r.commit("처음");
    r.put("a.txt", "2\n");
    r.put("b.txt", "2\n");
    r.put("[새] 파일.txt", "1\n");
    std::fs::remove_file(r.1.join("gone.txt")).unwrap();
    git(&r.1, &["add", "b.txt"]);
    let s = work::state(&r.1).unwrap();
    assert_eq!((s.branch.as_deref(), s.upstream.as_deref(), s.busy), (Some("main"), None, None));

    let paths = ["a.txt", "[새] 파일.txt", "gone.txt"].map(String::from);
    let plan = CommitPlan { message: "고른 것만\n\n# 설명", paths: &paths, amend: false, push: false };
    go(&r.1, &work::commit(&s, &plan, &work).unwrap());
    let left: Vec<String> = changed(&r.1, "HEAD").unwrap().into_iter().map(|c| c.path).collect();
    assert_eq!(left, ["b.txt"]);
    assert_eq!(git(&r.1, &["diff", "--cached", "--name-only"]), "b.txt", "스테이징해 둔 것은 그대로다");
    let c = history::find(&r.1, "HEAD").unwrap();
    assert_eq!((c.subject.as_str(), work::last_message(&r.1).as_str()), ("고른 것만", "고른 것만\n\n# 설명"));

    // 설명만 고친다.
    let plan = CommitPlan { message: "다시 쓴 설명", paths: &[], amend: true, push: false };
    go(&r.1, &work::commit(&s, &plan, &work).unwrap());
    let log = history::log(&r.1, &Scope::default(), 10).unwrap();
    assert_eq!(subjects(&log), ["다시 쓴 설명", "처음"]);
    assert_eq!(changed(&r.1, "HEAD").unwrap().len(), 1);
}

#[test]
fn branches_and_remotes() {
    let r = Repo::new();
    r.put("a.txt", "1\n");
    r.commit("처음");
    let bare = r.0.path().join("원격.git");
    git(&r.1, &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
    git(&r.1, &["remote", "add", "origin", bare.to_str().unwrap()]);
    let s = work::state(&r.1).unwrap();
    assert_eq!(history::unpushed(&r.1).len(), 1);
    go(&r.1, &[work::push(&s)]);
    let s = work::state(&r.1).unwrap();
    assert_eq!((s.upstream.as_deref(), s.ahead, s.behind), (Some("origin/main"), 0, 0));
    assert!(history::unpushed(&r.1).is_empty());

    // 다른 사람이 올린 브랜치로 옮긴다.
    let other = r.0.path().join("other");
    git(r.0.path(), &["clone", "-q", bare.to_str().unwrap(), other.to_str().unwrap()]);
    Repo::setup(&other);
    git(&other, &["switch", "-q", "-c", "feat/x"]);
    std::fs::write(other.join("a.txt"), "x\n").unwrap();
    git(&other, &["commit", "-qam", "x"]);
    git(&other, &["push", "-q", "-u", "origin", "feat/x"]);
    go(&r.1, &[work::fetch()]);
    let s = work::state(&r.1).unwrap();
    assert_eq!(s.remote, ["origin/feat/x", "origin/main"]);
    // 고치던 내용이 덮이면 거절하고 그대로 둔다.
    r.put("a.txt", "내가 고치던 것\n");
    assert!(work::switch(&r.1, &s, "origin/feat/x").is_err());
    assert_eq!(std::fs::read_to_string(r.1.join("a.txt")).unwrap(), "내가 고치던 것\n");
    work::stash(&r.1).unwrap();
    work::switch(&r.1, &s, "origin/feat/x").unwrap();
    let now = work::state(&r.1).unwrap();
    assert_eq!(
        (now.branch.as_deref(), now.upstream.as_deref(), now.stashes),
        (Some("feat/x"), Some("origin/feat/x"), 1)
    );
    work::switch(&r.1, &now, "main").unwrap();
    work::unstash(&r.1).unwrap();
    assert_eq!(std::fs::read_to_string(r.1.join("a.txt")).unwrap(), "내가 고치던 것\n");

    assert!(work::create(&r.1, "a b", None).is_err());
    assert!(work::create(&r.1, "--orphan", None).is_err());
    work::create(&r.1, "feat/y", Some("main")).unwrap();
    assert_eq!(work::state(&r.1).unwrap().branch.as_deref(), Some("feat/y"));
    assert_eq!(work::pull(Pull::FastForward)[1..], ["pull", "--ff-only"]);
}
