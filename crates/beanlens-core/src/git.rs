//! git 명령으로 기준점과 작업 폴더의 차이를 읽는다.

pub mod history;
pub mod work;

use crate::text::Lang;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    /// 프로젝트 폴더 기준 경로
    pub path: String,
    pub status: FileStatus,
}

/// git을 쓰다 난 문제
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// git을 띄우지 못했거나 말을 주고받다 끊겼다
    NoGit(String),
    NotARepository,
    /// 커밋이 하나도 없다
    NoCommits,
    UnknownBase(String),
    /// 고른 기준과 지금 브랜치가 이어지지 않는다
    Unrelated(String),
    BadBranchName(String),
    /// git이 한 말 그대로
    Said(String),
}

impl Error {
    pub fn text(&self, l: Lang) -> String {
        match (l, self) {
            (Lang::Ko, Error::NoGit(e)) => format!("git을 실행할 수 없습니다 ({e})"),
            (Lang::En, Error::NoGit(e)) => format!("Could not run git ({e})"),
            (Lang::Ko, Error::NotARepository) => "git 저장소가 아닙니다".into(),
            (Lang::En, Error::NotARepository) => "Not a git repository".into(),
            (Lang::Ko, Error::NoCommits) => "아직 커밋이 없습니다".into(),
            (Lang::En, Error::NoCommits) => "No commits yet".into(),
            (Lang::Ko, Error::UnknownBase(r)) => format!("기준점 '{r}'을 찾을 수 없습니다"),
            (Lang::En, Error::UnknownBase(r)) => format!("Cannot find '{r}' to compare with"),
            (Lang::Ko, Error::Unrelated(r)) => format!("'{r}'과 현재 브랜치 사이에 공통 조상이 없습니다"),
            (Lang::En, Error::Unrelated(r)) => format!("'{r}' and the current branch have no common ancestor"),
            (Lang::Ko, Error::BadBranchName(n)) => format!("브랜치 이름으로 쓸 수 없습니다: {n}"),
            (Lang::En, Error::BadBranchName(n)) => format!("Not a valid branch name: {n}"),
            (_, Error::Said(s)) => s.clone(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text(Lang::En))
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::NoGit(e.to_string())
    }
}

thread_local! {
    static KEEP_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 이 스레드에서 git을 띄우면 개발용 빌드가 바로 알린다. 저장소가 크거나 바이러스 검사가 끼어들면 git 하나가 수백 ms를
/// 잡아먹으므로, 화면을 그리는 스레드에서 부른다.
pub fn keep_off_this_thread() {
    KEEP_OFF.set(true);
}

fn check_thread() {
    debug_assert!(!KEEP_OFF.get(), "화면을 그리는 스레드에서 git을 띄웠다");
}

/// 설치했지만 `PATH`에 없는 때가 있다. 흔한 자리에서 찾는다.
fn program() -> String {
    static P: OnceLock<String> = OnceLock::new();
    P.get_or_init(|| {
        let exe = if cfg!(windows) { "git.exe" } else { "git" };
        let path = std::env::var_os("PATH").unwrap_or_default();
        if std::env::split_paths(&path).any(|d| d.join(exe).is_file()) || !cfg!(windows) {
            return "git".into();
        }
        let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
        [var("ProgramFiles"), var("ProgramW6432"), var("LOCALAPPDATA").map(|d| d.join("Programs"))]
            .into_iter()
            .flatten()
            .map(|d| d.join("Git").join("cmd").join(exe))
            .find(|f| f.is_file())
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| "git".into())
    })
    .clone()
}

/// 저장소 설정이 다른 프로그램을 실행시키지 않게 막는다.
fn git(root: &Path) -> Command {
    check_thread();
    let mut c = Command::new(program());
    c.current_dir(root)
        .args(["-c", "core.fsmonitor=false", "-c", "core.quotepath=false", "-c", "core.pager=cat"])
        .args(["-c", "log.showSignature=false"])
        .args(["-c", if cfg!(windows) { "core.hooksPath=NUL" } else { "core.hooksPath=/dev/null" }])
        // 오류를 글로 알아봐야 하는 때가 있다. 사용자의 언어로 옮긴 글은 알아볼 수 없다.
        .env("LC_ALL", "C")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    // 창 프로그램에서 부를 때 콘솔 창이 깜빡이지 않게 한다.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
    c
}

fn run(root: &Path, args: &[&str]) -> Result<Vec<u8>, Error> {
    let o = git(root).args(args).output()?;
    if o.status.success() { Ok(o.stdout) } else { Err(Error::Said(String::from_utf8_lossy(&o.stderr).trim().into())) }
}

fn text(root: &Path, args: &[&str]) -> Result<String, Error> {
    run(root, args).map(|b| String::from_utf8_lossy(&b).trim().to_string())
}

/// 기준점을 커밋 번호로 바꾼다. `HEAD`가 아니면 현재 커밋과의 공통 조상을 쓴다.
pub fn base(root: &Path, rev: &str) -> Result<String, Error> {
    text(root, &["rev-parse", "--is-inside-work-tree"]).map_err(|e| match e {
        Error::Said(_) => Error::NotARepository,
        e => e,
    })?;
    // `-`로 시작하는 값이 옵션으로 읽히지 않게 한다.
    let commit =
        |r: &str| text(root, &["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{r}^{{commit}}")]);
    let c = commit(rev).map_err(|_| if rev == "HEAD" { Error::NoCommits } else { Error::UnknownBase(rev.into()) })?;
    if rev == "HEAD" {
        return Ok(c);
    }
    text(root, &["merge-base", &c, "HEAD"]).map_err(|_| Error::Unrelated(rev.into()))
}

/// 커밋하지 않은 변경과 추적하지 않는 새 파일까지 포함한다.
pub fn changed(root: &Path, base: &str) -> Result<Vec<ChangedFile>, Error> {
    let d = run(
        root,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--ignore-submodules",
            "--relative",
            "--name-status",
            "-z",
            base,
            "--",
        ],
    )?;
    let mut out = vec![];
    let mut it = d.split(|b| *b == 0).map(|b| String::from_utf8_lossy(b).into_owned());
    while let (Some(s), Some(p)) = (it.next(), it.next()) {
        let status = match s.as_str() {
            "A" => FileStatus::Added,
            "D" => FileStatus::Deleted,
            "" => break,
            _ => FileStatus::Modified,
        };
        out.push(ChangedFile { path: p, status });
    }
    let u = run(root, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    for p in u.split(|b| *b == 0).filter(|b| !b.is_empty()) {
        let path = String::from_utf8_lossy(p).into_owned();
        // 색인에서는 지워졌지만 파일은 남아 있으면 두 목록에 모두 나온다.
        match out.iter_mut().find(|c| c.path == path) {
            Some(c) => c.status = FileStatus::Modified,
            None => out.push(ChangedFile { path, status: FileStatus::Added }),
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// 기준점의 파일 내용. 없는 파일은 결과에서 빠진다.
pub fn contents(root: &Path, base: &str, paths: &[String]) -> Result<HashMap<String, String>, Error> {
    let mut out = HashMap::new();
    // 줄 단위 규약이라 줄바꿈이 든 경로는 물어볼 수 없다.
    let paths: Vec<&String> = paths.iter().filter(|p| !p.contains('\n')).collect();
    if paths.is_empty() {
        return Ok(out);
    }
    let mut c = git(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = c.stdin.take().ok_or_else(|| Error::NoGit("stdin".into()))?;
    let mut r = BufReader::new(c.stdout.take().ok_or_else(|| Error::NoGit("stdout".into()))?);
    // 하나씩 묻고 읽어야 양쪽 버퍼가 차서 멈추는 일이 없다.
    for p in paths {
        writeln!(stdin, "{base}:./{p}")?;
        stdin.flush()?;
        let mut head = String::new();
        r.read_line(&mut head)?;
        let mut w = head.trim_end().rsplitn(3, ' ');
        let size = w.next().and_then(|s| s.parse::<usize>().ok());
        let kind = w.next();
        let Some(size) = size else { continue };
        let mut b = vec![0; size + 1];
        r.read_exact(&mut b)?;
        b.pop();
        if kind == Some("blob") {
            out.insert(p.clone(), crate::charset::text(b));
        }
    }
    drop(stdin);
    let _ = c.wait();
    Ok(out)
}

pub fn branch(root: &Path) -> Option<String> {
    text(root, &["symbolic-ref", "--short", "-q", "HEAD"]).ok().filter(|s| !s.is_empty())
}

/// 비교 기준으로 고를 수 있는 로컬·원격 브랜치
pub fn branches(root: &Path) -> Vec<String> {
    text(root, &["for-each-ref", "--format=%(refname:short)", "refs/heads", "refs/remotes"])
        .map(|s| s.lines().filter(|l| !l.ends_with("/HEAD")).map(str::to_string).collect())
        .unwrap_or_default()
}

pub fn toplevel(root: &Path) -> Option<PathBuf> {
    text(root, &["rev-parse", "--show-toplevel"]).ok().map(PathBuf::from)
}

/// 한 파일의 통합 diff. 추적하지 않는 새 파일은 전체를 추가로 만든다.
pub fn patch(root: &Path, base: &str, path: &str, context: usize) -> Result<String, Error> {
    let u = format!("-U{context}");
    let d = run(
        root,
        &["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--no-renames", "--relative", &u, base, "--", path],
    )?;
    if !d.is_empty() {
        return Ok(crate::charset::text(d));
    }
    let tracked = !run(root, &["ls-files", "-z", "--", path])?.is_empty();
    let Some(text) = (!tracked).then(|| crate::project::read_lossy(&root.join(path))).flatten() else {
        return Ok(String::new());
    };
    let n = text.lines().count();
    if n == 0 {
        return Ok(String::new());
    }
    let mut out = format!("--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{n} @@\n");
    for l in text.lines() {
        out.push('+');
        out.push_str(l);
        out.push('\n');
    }
    if !text.ends_with('\n') {
        out.push_str("\\ No newline at end of file\n");
    }
    Ok(out)
}

/// 작업 폴더의 파일 하나를 기준점의 내용으로 되돌린다. 스테이징한 것은 건드리지 않는다.
pub fn restore(root: &Path, base: &str, path: &str) -> Result<(), Error> {
    run(root, &["--literal-pathspecs", "restore", "--source", base, "--worktree", "--", path]).map(drop)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineMark {
    Added,
    Changed,
    /// 이 줄 위에서 지워진 줄이 있다
    RemovedAbove,
}

/// `-U0` diff에서 새 파일의 바뀐 줄(1부터)을 읽는다.
pub fn marks(patch: &str) -> Vec<(u32, LineMark)> {
    let mut out = vec![];
    for l in patch.lines().filter(|l| l.starts_with("@@ ")) {
        let mut it = l.split_whitespace().skip(1);
        let range = |s: Option<&str>| -> Option<(u32, u32)> {
            let s = s?.get(1..)?;
            Some(match s.split_once(',') {
                Some((a, b)) => (a.parse().ok()?, b.parse().ok()?),
                None => (s.parse().ok()?, 1),
            })
        };
        let (Some((_, gone)), Some((start, new))) = (range(it.next()), range(it.next())) else { continue };
        if new == 0 {
            out.push((start + 1, LineMark::RemovedAbove));
        }
        let m = if gone == 0 { LineMark::Added } else { LineMark::Changed };
        out.extend((start..start + new).map(|n| (n, m)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_marks() {
        let p = "--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n@@ -3,2 +2,0 @@ fn\n-c\n-d\n@@ -9,0 +8,2 @@\n+e\n+f\n";
        use LineMark::*;
        assert_eq!(marks(p), [(1, Changed), (3, RemovedAbove), (8, Added), (9, Added)]);
    }
}
