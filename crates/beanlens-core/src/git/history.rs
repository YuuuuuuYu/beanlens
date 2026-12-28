//! 지난 커밋: 목록, 커밋 하나의 변경, 두 지점의 비교, 줄마다 마지막 커밋. 모두 읽기만 한다.

use super::{FileStatus, run, text};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// 이보다 큰 변경은 앞부분만 보여준다. 화면이 멈추지 않게 한다.
const MAX_PATCH: usize = 3 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ref {
    Local(String),
    Remote(String),
    Tag(String),
}

impl Ref {
    pub fn name(&self) -> &str {
        let (Ref::Local(n) | Ref::Remote(n) | Ref::Tag(n)) = self;
        n
    }

    /// `HEAD -> refs/heads/main`, `tag: refs/tags/v1`, `refs/remotes/origin/main`
    fn parse(s: &str) -> Option<Self> {
        let s = s.trim_start_matches("HEAD -> ").trim_start_matches("tag: ");
        let under = |p: &str| s.strip_prefix(p).map(str::to_string);
        under("refs/heads/")
            .map(Ref::Local)
            .or_else(|| under("refs/tags/").map(Ref::Tag))
            .or_else(|| under("refs/remotes/").filter(|r| !r.ends_with("/HEAD")).map(Ref::Remote))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    /// 커밋한 때(초)
    pub time: i64,
    /// 이 컴퓨터의 시간대로 쓴 `2026-12-28 13:39`
    pub date: String,
    /// 이 커밋을 가리키는 브랜치와 태그
    pub refs: Vec<Ref>,
    pub subject: String,
    /// 파일 히스토리에서, 그때의 경로. 이름이 바뀌었으면 지금과 다르다
    pub path: Option<String>,
}

impl Commit {
    pub fn short(&self) -> &str {
        &self.id[..self.id.len().min(8)]
    }

    /// 비교할 앞 지점. 합친 커밋은 첫 부모, 첫 커밋은 빈 나무
    pub fn before(&self) -> String {
        self.parents.first().cloned().unwrap_or_else(|| empty_tree(self.id.len()).into())
    }
}

fn empty_tree(id_len: usize) -> &'static str {
    if id_len > 40 {
        "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321"
    } else {
        "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
    }
}

/// 어디의 히스토리인가
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scope {
    /// 브랜치나 `a..b`. 없으면 지금 브랜치
    pub rev: Option<String>,
    /// 파일이나 폴더. 없으면 프로젝트 전체
    pub path: Option<String>,
    /// 이 줄들(1부터)이 바뀐 커밋만. 마지막 커밋에서의 줄이다
    pub lines: Option<(u32, u32)>,
}

const FORMAT: &str = "--format=%x1e%H%x1f%P%x1f%an%x1f%at%x1f%ad%x1f%D%x1f%s";

pub fn log(root: &Path, scope: &Scope, count: usize) -> Result<Vec<Commit>, String> {
    let n = format!("-n{count}");
    let mut a = vec!["log", &n, FORMAT, "--date=format-local:%Y-%m-%d %H:%M", "--no-color", "--decorate=full"];
    let range = scope.lines.zip(scope.path.as_ref()).map(|((s, e), p)| format!("-L{s},{e}:{p}"));
    let file = scope.path.as_ref().filter(|p| !p.ends_with('/'));
    match (&range, file) {
        (Some(r), _) => a.extend([r.as_str(), "--no-patch"]),
        (None, Some(_)) => a.extend(["--follow", "--name-status", "--relative"]),
        _ => {}
    }
    // 옵션으로 읽히지 않게 한다.
    let rev = scope.rev.as_deref().unwrap_or("HEAD");
    a.extend(["--end-of-options", rev]);
    if range.is_none() {
        a.push("--");
        // 저장소의 일부만 열었으면 그 폴더의 커밋만 보여준다. 전체를 열었을 때 `.`을 넘기면 합친 커밋이 빠진다.
        let part = || text(root, &["rev-parse", "--show-prefix"]).is_ok_and(|p| !p.is_empty());
        match &scope.path {
            Some(p) => a.push(p),
            None if part() => a.push("."),
            None => {}
        }
    }
    let out = run(root, &a).map_err(|e| {
        if e.contains("does not have any commits")
            || e.contains("ambiguous argument 'HEAD'")
            || e.contains("bad revision 'HEAD'")
        {
            "아직 커밋이 없습니다".to_string()
        } else {
            e
        }
    })?;
    Ok(parse_log(&String::from_utf8_lossy(&out)))
}

fn parse_log(out: &str) -> Vec<Commit> {
    out.split('\u{1e}')
        .skip(1)
        .filter_map(|c| {
            let (head, rest) = c.split_once('\n').unwrap_or((c, ""));
            let mut f = head.split('\u{1f}');
            let mut next = || f.next().unwrap_or("").to_string();
            let id = next();
            if id.is_empty() {
                return None;
            }
            // `R100\t예전\t지금`이나 `M\t경로`
            let path = rest.lines().rev().find(|l| l.contains('\t')).and_then(|l| l.rsplit('\t').next());
            Some(Commit {
                id,
                parents: next().split_whitespace().map(str::to_string).collect(),
                author: next(),
                time: next().parse().unwrap_or(0),
                date: next(),
                refs: next().split(", ").filter_map(Ref::parse).collect(),
                subject: next(),
                path: path.map(str::to_string),
            })
        })
        .collect()
}

/// 아직 올리지 않은 커밋. 올릴 곳이 정해지지 않았으면 어느 원격에도 없는 커밋
pub fn unpushed(root: &Path) -> HashSet<String> {
    let ids = |a: &[&str]| text(root, a).map(|s| s.lines().map(str::to_string).collect::<HashSet<_>>());
    ids(&["rev-list", "-n500", "@{upstream}..HEAD"])
        .or_else(|_| {
            // 원격이 아예 없으면 모든 커밋이 해당되므로 표시하지 않는다.
            if text(root, &["remote"]).is_ok_and(|r| !r.is_empty()) {
                ids(&["rev-list", "-n500", "HEAD", "--not", "--remotes"])
            } else {
                Ok(HashSet::new())
            }
        })
        .unwrap_or_default()
}

/// 제목을 뺀 나머지 설명
pub fn body(root: &Path, id: &str) -> String {
    text(root, &["show", "--no-patch", "--format=%b", "--end-of-options", id]).unwrap_or_default()
}

/// 이름이나 앞자리로 커밋 하나를 찾는다.
pub fn find(root: &Path, rev: &str) -> Option<Commit> {
    let out = run(
        root,
        &[
            "log",
            "-n1",
            FORMAT,
            "--date=format-local:%Y-%m-%d %H:%M",
            "--no-color",
            "--decorate=full",
            "--end-of-options",
            rev,
            "--",
        ],
    );
    parse_log(&String::from_utf8_lossy(&out.ok()?)).into_iter().next()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub status: FileStatus,
    pub path: String,
    /// 이름이 바뀌기 전의 경로
    pub before: Option<String>,
}

fn diff_args<'a>(from: &'a str, to: Option<&'a str>) -> Vec<&'a str> {
    let mut a = vec!["--no-ext-diff", "--no-textconv", "--no-color", "-M", "--ignore-submodules", "--relative"];
    a.push("--end-of-options");
    a.push(from);
    a.extend(to);
    a
}

/// 두 지점에서 다른 파일. `to`가 없으면 지금 작업 폴더와 견준다.
pub fn files(root: &Path, from: &str, to: Option<&str>) -> Result<Vec<FileChange>, String> {
    let mut a = vec!["diff", "--name-status", "-z"];
    a.extend(diff_args(from, to));
    a.push("--");
    let out = run(root, &a)?;
    let mut it = out.split(|b| *b == 0).map(|b| String::from_utf8_lossy(b).into_owned());
    let mut v = vec![];
    while let Some(s) = it.next().filter(|s| !s.is_empty()) {
        let Some(first) = it.next() else { break };
        v.push(match s.as_bytes()[0] {
            b'R' | b'C' => {
                let Some(path) = it.next() else { break };
                FileChange { status: FileStatus::Modified, path, before: Some(first) }
            }
            b'A' => FileChange { status: FileStatus::Added, path: first, before: None },
            b'D' => FileChange { status: FileStatus::Deleted, path: first, before: None },
            _ => FileChange { status: FileStatus::Modified, path: first, before: None },
        });
    }
    Ok(v)
}

/// 두 지점의 차이. 너무 크면 앞의 파일들만 담고 참을 함께 돌려준다.
pub fn compare(root: &Path, from: &str, to: Option<&str>, paths: &[&str]) -> Result<(String, bool), String> {
    let mut a = vec!["--literal-pathspecs", "diff", "-U4"];
    a.extend(diff_args(from, to));
    a.push("--");
    a.extend(paths);
    let out = run(root, &a)?;
    if out.len() <= MAX_PATCH {
        return Ok((crate::charset::text(out), false));
    }
    let mut s = crate::charset::text(out);
    let mut end = MAX_PATCH.min(s.len());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    // 파일의 경계에서 자른다. 첫 파일부터 크면 줄의 경계에서 자를 수 없어 비운다.
    let cut = s[..end].rfind("\ndiff --git ").map(|i| i + 1).unwrap_or(0);
    s.truncate(cut);
    Ok((s, true))
}

/// 한 줄을 마지막으로 바꾼 커밋
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Blame {
    /// 줄(0부터) → `commits`에서의 자리. 아직 커밋하지 않은 줄은 없다
    pub lines: Vec<Option<usize>>,
    pub commits: Vec<Commit>,
}

impl Blame {
    pub fn at(&self, line: u32) -> Option<&Commit> {
        self.commits.get((*self.lines.get(line as usize)?)?)
    }
}

/// 디스크에 있는 파일의 줄마다 마지막 커밋
pub fn blame(root: &Path, path: &str) -> Result<Blame, String> {
    let out = run(root, &["blame", "--no-textconv", "--porcelain", "--", path])?;
    Ok(parse_blame(&String::from_utf8_lossy(&out)))
}

fn parse_blame(s: &str) -> Blame {
    let mut out = Blame::default();
    let mut known: HashMap<String, Option<usize>> = HashMap::new();
    let mut now: Option<String> = None;
    for l in s.lines() {
        if l.starts_with('\t') {
            out.lines.push(now.take().and_then(|id| known.get(&id).copied().flatten()));
            continue;
        }
        let (k, v) = l.split_once(' ').unwrap_or((l, ""));
        if now.is_none() {
            now = Some(k.to_string());
            if !known.contains_key(k) {
                let real = k.bytes().any(|b| b != b'0');
                known.insert(k.to_string(), real.then_some(out.commits.len()));
                if real {
                    out.commits.push(Commit { id: k.to_string(), ..Default::default() });
                }
            }
            continue;
        }
        let Some(c) = now.as_ref().and_then(|id| known.get(id).copied().flatten()).map(|i| &mut out.commits[i]) else {
            continue;
        };
        match k {
            "author" => c.author = v.to_string(),
            "author-time" => c.time = v.parse().unwrap_or(0),
            "summary" => c.subject = v.to_string(),
            _ => {}
        }
    }
    out
}
