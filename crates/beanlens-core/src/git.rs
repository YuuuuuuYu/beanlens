//! git 명령으로 기준점과 작업 폴더의 차이를 읽는다.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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

/// 저장소 설정이 다른 프로그램을 실행시키지 않게 막는다.
fn git(root: &Path) -> Command {
    let mut c = Command::new("git");
    c.current_dir(root)
        .args(["-c", "core.fsmonitor=false", "-c", "core.quotepath=false", "-c", "core.pager=cat"])
        .args(["-c", if cfg!(windows) { "core.hooksPath=NUL" } else { "core.hooksPath=/dev/null" }])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    c
}

fn run(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let o = git(root).args(args).output().map_err(|e| format!("git을 실행할 수 없습니다 ({e})"))?;
    if o.status.success() { Ok(o.stdout) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

fn text(root: &Path, args: &[&str]) -> Result<String, String> {
    run(root, args).map(|b| String::from_utf8_lossy(&b).trim().to_string())
}

/// 기준점을 커밋 번호로 바꾼다. `HEAD`가 아니면 현재 커밋과의 공통 조상을 쓴다.
pub fn base(root: &Path, rev: &str) -> Result<String, String> {
    text(root, &["rev-parse", "--is-inside-work-tree"]).map_err(|_| "git 저장소가 아닙니다".to_string())?;
    // `-`로 시작하는 값이 옵션으로 읽히지 않게 한다.
    let commit =
        |r: &str| text(root, &["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{r}^{{commit}}")]);
    let c = commit(rev).map_err(|_| {
        if rev == "HEAD" {
            "아직 커밋이 없어 비교할 기준이 없습니다".to_string()
        } else {
            format!("기준점 '{rev}'을 찾을 수 없습니다")
        }
    })?;
    if rev == "HEAD" {
        return Ok(c);
    }
    text(root, &["merge-base", &c, "HEAD"]).map_err(|_| format!("'{rev}'과 현재 브랜치 사이에 공통 조상이 없습니다"))
}

/// 커밋하지 않은 변경과 추적하지 않는 새 파일까지 포함한다.
pub fn changed(root: &Path, base: &str) -> Result<Vec<ChangedFile>, String> {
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
pub fn contents(root: &Path, base: &str, paths: &[String]) -> Result<HashMap<String, String>, String> {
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
        .spawn()
        .map_err(|e| format!("git을 실행할 수 없습니다 ({e})"))?;
    let mut stdin = c.stdin.take().ok_or("git 입력을 열 수 없습니다")?;
    let mut r = BufReader::new(c.stdout.take().ok_or("git 출력을 열 수 없습니다")?);
    // 하나씩 묻고 읽어야 양쪽 버퍼가 차서 멈추는 일이 없다.
    for p in paths {
        writeln!(stdin, "{base}:./{p}").map_err(|e| e.to_string())?;
        stdin.flush().map_err(|e| e.to_string())?;
        let mut head = String::new();
        r.read_line(&mut head).map_err(|e| e.to_string())?;
        let mut w = head.trim_end().rsplitn(3, ' ');
        let size = w.next().and_then(|s| s.parse::<usize>().ok());
        let kind = w.next();
        let Some(size) = size else { continue };
        let mut b = vec![0; size + 1];
        r.read_exact(&mut b).map_err(|e| e.to_string())?;
        b.pop();
        if kind == Some("blob") {
            out.insert(p.clone(), String::from_utf8_lossy(&b).into_owned());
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
