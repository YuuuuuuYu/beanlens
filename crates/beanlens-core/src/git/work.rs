//! 저장소를 바꾸는 일: 브랜치 전환, 커밋, 올리기와 받기.
//!
//! 사용자가 누를 때만 한다. 커밋·올리기·받기는 터미널에서 실행할 명령으로 만든다.
//! 훅의 출력과 로그인 물음이 그대로 보이고, 사용자가 직접 친 것과 똑같이 동작한다.

use super::{program, text};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// 지금 저장소의 상태
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct State {
    pub branch: Option<String>,
    /// 브랜치 없이 커밋에 서 있으면 그 번호
    pub detached: Option<String>,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub remotes: Vec<String>,
    pub local: Vec<String>,
    pub remote: Vec<String>,
    pub stashes: usize,
    /// 끝나지 않은 일: `merge`, `rebase`, `cherry-pick`, `revert`
    pub busy: Option<&'static str>,
}

/// 화면을 새로 그릴 때마다 부르므로 git을 되도록 적게 띄운다.
pub fn state(root: &Path) -> Option<State> {
    let dir = PathBuf::from(text(root, &["rev-parse", "--absolute-git-dir"]).ok()?);
    let mut s = State { branch: super::branch(root), ..Default::default() };
    let format = "--format=%(refname)%1f%(HEAD)%1f%(upstream:short)%1f%(upstream:track,nobracket)";
    let all =
        text(root, &["for-each-ref", "--sort=-committerdate", format, "refs/heads", "refs/remotes", "refs/stash"]);
    for l in all.unwrap_or_default().lines() {
        let mut f = l.trim_end().split('\u{1f}');
        let mut next = || f.next().unwrap_or("");
        let (name, head, upstream, track) = (next(), next(), next(), next());
        if let Some(b) = name.strip_prefix("refs/heads/") {
            s.local.push(b.to_string());
            if head == "*" && !upstream.is_empty() {
                s.upstream = Some(upstream.to_string());
                // `ahead 1, behind 2`. 원격에서 지워졌으면 `gone`
                let n = |k: &str| track.split(", ").find_map(|t| t.strip_prefix(k)?.trim().parse().ok()).unwrap_or(0);
                (s.ahead, s.behind) = (n("ahead"), n("behind"));
                if track == "gone" {
                    s.upstream = None;
                }
            }
        } else if let Some(b) = name.strip_prefix("refs/remotes/") {
            if !b.ends_with("/HEAD") {
                s.remote.push(b.to_string());
            }
        } else {
            let list = text(root, &["stash", "list", "--format=%H"]).unwrap_or_default();
            s.stashes = list.lines().count();
        }
    }
    if s.branch.is_none() {
        s.detached = text(root, &["rev-parse", "--short", "HEAD"]).ok();
    }
    s.remotes = text(root, &["remote"]).map(|r| r.lines().map(str::to_string).collect()).unwrap_or_default();
    let busy = [
        ("MERGE_HEAD", "merge"),
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
    ];
    s.busy = busy.iter().find(|(f, _)| dir.join(f).exists()).map(|x| x.1);
    Some(s)
}

/// 사용자의 설정과 훅을 그대로 쓴다. 물어볼 수 없는 자리라 입력은 막는다.
fn own(root: &Path, args: &[&str]) -> Result<String, String> {
    super::check_thread();
    let mut c = Command::new(program());
    c.current_dir(root).args(args).env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
    let o = c.output().map_err(|e| format!("git을 실행할 수 없습니다 ({e})"))?;
    let say = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    if o.status.success() { Ok(say(&o.stdout)) } else { Err(say(&o.stderr)) }
}

/// 브랜치를 옮긴다. `origin/x`를 고르면 그것을 따르는 `x`를 만든다.
/// 고치던 내용이 덮이는 경우에는 git이 거절하고, 아무것도 바뀌지 않는다.
pub fn switch(root: &Path, s: &State, name: &str) -> Result<(), String> {
    if s.local.iter().any(|b| b == name) {
        return own(root, &["switch", "--end-of-options", name]).map(drop);
    }
    let short = s.remotes.iter().find_map(|r| name.strip_prefix(&format!("{r}/"))).unwrap_or(name);
    if s.local.iter().any(|b| b == short) {
        return own(root, &["switch", "--end-of-options", short]).map(drop);
    }
    own(root, &["switch", "--track", "-c", short, "--end-of-options", name]).map(drop)
}

/// 새 브랜치를 만들고 옮긴다. `from`이 없으면 지금 커밋에서 시작한다.
pub fn create(root: &Path, name: &str, from: Option<&str>) -> Result<(), String> {
    if name.starts_with('-') || text(root, &["check-ref-format", "--branch", name]).is_err() {
        return Err(format!("브랜치 이름으로 쓸 수 없습니다: {name}"));
    }
    let mut a = vec!["switch", "-c", name];
    if let Some(f) = from {
        a.extend(["--no-track", "--end-of-options", f]);
    }
    own(root, &a).map(drop)
}

/// 커밋하지 않은 변경을 잠시 치운다. 새 파일도 함께 치운다.
pub fn stash(root: &Path) -> Result<(), String> {
    own(root, &["stash", "push", "--include-untracked"]).map(drop)
}

/// 마지막으로 치운 것을 되살린다. 겹쳐서 실패하면 치운 것은 그대로 남는다.
pub fn unstash(root: &Path) -> Result<(), String> {
    own(root, &["stash", "pop"]).map(drop)
}

/// 마지막 커밋의 설명 전체
pub fn last_message(root: &Path) -> String {
    text(root, &["log", "-n1", "--format=%B"]).unwrap_or_default()
}

pub struct CommitPlan<'a> {
    pub message: &'a str,
    pub paths: &'a [String],
    /// 마지막 커밋을 고친다
    pub amend: bool,
    pub push: bool,
}

/// 고른 파일만 커밋하는 명령들. 따로 스테이징해 둔 다른 파일은 그대로 남는다.
pub fn commit(s: &State, c: &CommitPlan, work: &Path) -> std::io::Result<Vec<Vec<String>>> {
    std::fs::create_dir_all(work)?;
    let id = std::process::id();
    let (message, list) = (work.join(format!("commit-{id}.txt")), work.join(format!("commit-{id}.list")));
    std::fs::write(&message, c.message)?;
    std::fs::write(&list, c.paths.join("\0"))?;
    let from = format!("--pathspec-from-file={}", list.display());
    let git = |a: &[&str]| -> Vec<String> {
        std::iter::once(program())
            .chain(["--literal-pathspecs".into()])
            .chain(a.iter().map(|s| s.to_string()))
            .collect()
    };
    let mut steps = vec![];
    if !c.paths.is_empty() {
        steps.push(git(&["add", "--all", &from, "--pathspec-file-nul"]));
    }
    let file = message.to_string_lossy().into_owned();
    let mut a = vec!["commit", "-F", &file];
    if c.amend {
        a.push("--amend");
    }
    // 합치는 중에는 일부만 커밋할 수 없다.
    if s.busy.is_none() && (!c.paths.is_empty() || c.amend) {
        a.push("--only");
        if !c.paths.is_empty() {
            a.extend([from.as_str(), "--pathspec-file-nul"]);
        }
    }
    steps.push(git(&a));
    if c.push {
        steps.push(push(s));
    }
    Ok(steps)
}

fn plain(a: &[&str]) -> Vec<String> {
    std::iter::once(program()).chain(a.iter().map(|s| s.to_string())).collect()
}

/// 올릴 곳이 정해지지 않은 브랜치는 처음 올릴 때 정한다.
pub fn push(s: &State) -> Vec<String> {
    match (&s.upstream, &s.branch, s.remotes.iter().find(|r| *r == "origin").or(s.remotes.first())) {
        (None, Some(b), Some(r)) => plain(&["push", "--set-upstream", r, b]),
        _ => plain(&["push"]),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pull {
    /// 내 커밋이 없을 때만
    FastForward,
    Rebase,
    Merge,
}

pub fn pull(how: Pull) -> Vec<String> {
    plain(match how {
        Pull::FastForward => &["pull", "--ff-only"],
        Pull::Rebase => &["pull", "--rebase"],
        Pull::Merge => &["pull", "--no-rebase", "--no-edit"],
    })
}

pub fn fetch() -> Vec<String> {
    plain(&["fetch", "--all", "--prune"])
}

/// 커밋 하나를 지금 브랜치에 옮겨 오거나(체리픽), 그 반대의 커밋을 만든다(리버트).
pub fn pick(id: &str) -> Vec<String> {
    plain(&["cherry-pick", id])
}

pub fn revert(id: &str) -> Vec<String> {
    plain(&["revert", "--no-edit", id])
}
