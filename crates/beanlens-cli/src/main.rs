use beanlens_core::flow::{Cut, FlowNode, flow};
use beanlens_core::git::{self, FileStatus};
use beanlens_core::ids::{MethodId, QueryId};
use beanlens_core::index::{BeanKind, EntryKind, Index, Target};
use beanlens_core::project::{FileData, Project};
use beanlens_core::review::{ChangeKind, Review, Status, review};
use beanlens_core::run::{self, RunKind, ide, jdk};
use beanlens_core::text::{self, Lang};
use beanlens_core::tidy::{self, Failed};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

const HELP_KO: &str = "\
beanlens - Spring 프로젝트를 실행하지 않고 읽어서 구조와 변경을 보여줍니다

사용법: beanlens <명령> [인자] [-C <프로젝트 폴더>]

  review             마지막 커밋 이후의 변경을 Spring 단위로 정리
    --base <기준>    비교할 브랜치나 커밋. 현재 브랜치가 갈라진 지점부터 비교
    --json           다른 도구나 에이전트가 읽을 수 있는 JSON
  scan               프로젝트 요약
  api [검색어]       API와 진입점 목록
  flow <대상>        API나 메서드에서 쿼리·테이블까지의 흐름
                     예) beanlens flow 'POST /orders'
                         beanlens flow OrderService.create
  table [이름]       테이블을 쓰는 쿼리와 그 쿼리에 닿는 API
  runs               IntelliJ·Eclipse 실행 구성과, 실행할 때 쓰는 명령
  java               이 프로젝트가 쓰는 자바와, 이 컴퓨터에서 찾은 JDK, IDE에서 가져올 수 있는 설정
  tidy [파일...]     바뀐 줄의 들여쓰기와 import 순서가 프로젝트 설정에 맞는지 확인
    --write          맞게 고쳐서 저장
    --all            바뀐 줄이 아니라 파일 전체

  -C <폴더>          프로젝트 폴더 (기본: 현재 폴더)
  -h, --help         도움말
  -V, --version      버전

언어: BEANLENS_LANG=ko 또는 en (기본: 시스템 언어)
";

const HELP_EN: &str = "\
beanlens - reads a Spring project without running it and shows its structure and changes

Usage: beanlens <command> [args] [-C <project dir>]

  review             changes since the last commit, grouped by Spring units
    --base <rev>     branch or commit to compare with, from where the current branch forked
    --json           JSON for other tools and agents
  scan               project summary
  api [filter]       APIs and other entry points
  flow <target>      flow from an API or method down to queries and tables
                     e.g. beanlens flow 'POST /orders'
                          beanlens flow OrderService.create
  table [name]       queries that use a table and the APIs that reach them
  runs               IntelliJ/Eclipse run configurations and the commands they become
  java               The Java this project uses, the JDKs found here, and what the IDE settings hold
  tidy [file...]     check indentation and import order of changed lines against project settings
    --write          fix them in place
    --all            whole files instead of changed lines

  -C <dir>           project directory (default: current)
  -h, --help         help
  -V, --version      version

Language: BEANLENS_LANG=ko or en (default: system language)
";

fn main() -> ExitCode {
    let mut out = String::new();
    let l = Lang::detect();
    let r = run(l, &mut out);
    // 출력이 중간에 끊겨도(`| head`) 오류로 보지 않는다.
    let _ = std::io::stdout().write_all(out.as_bytes());
    match r {
        Ok(code) => code,
        Err(e) => {
            eprintln!("beanlens: {e}");
            ExitCode::from(2)
        }
    }
}

fn run(l: Lang, out: &mut String) -> Result<ExitCode, String> {
    let mut args: Vec<String> = vec![];
    let mut dir = PathBuf::from(".");
    let mut base = "HEAD".to_string();
    let (mut json, mut write, mut all) = (false, false, false);
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "-C" => dir = it.next().ok_or(l.pick("-C 뒤에 폴더를 적어 주세요", "-C needs a directory"))?.into(),
            "--base" => base = it.next().ok_or(l.pick("--base 뒤에 기준을 적어 주세요", "--base needs a revision"))?,
            "--json" => json = true,
            "--write" => write = true,
            "--all" => all = true,
            "-h" | "--help" => {
                out.push_str(l.pick(HELP_KO, HELP_EN));
                return Ok(ExitCode::SUCCESS);
            }
            "-V" | "--version" => {
                out.push_str(&format!("beanlens {}\n", env!("CARGO_PKG_VERSION")));
                return Ok(ExitCode::SUCCESS);
            }
            _ => args.push(a),
        }
    }
    let Some(cmd) = args.first().cloned() else {
        out.push_str(l.pick(HELP_KO, HELP_EN));
        return Ok(ExitCode::SUCCESS);
    };
    if !matches!(cmd.as_str(), "review" | "scan" | "api" | "flow" | "table" | "runs" | "java" | "tidy") {
        return Err(format!("{}: {cmd} (beanlens --help)", l.pick("모르는 명령입니다", "unknown command")));
    }
    let p = Project::open(&dir).map_err(|e| {
        format!("{}: {} ({e})", dir.display(), l.pick("폴더를 열 수 없습니다", "cannot open directory"))
    })?;
    if cmd == "tidy" {
        return tidy_files(l, &p, &args[1..], &base, write, all, out);
    }
    let ix = Index::build(&p);
    let arg = args.get(1..).unwrap_or_default().join(" ");
    match cmd.as_str() {
        "review" => {
            let r = review(&p, &ix, &base, None).map_err(|e| e.text(l))?;
            if json {
                out.push_str(&serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?);
                out.push('\n');
            } else {
                show_review(l, &ix, &r, out);
            }
        }
        "scan" => scan(l, &p, &ix, out),
        "api" => api(&ix, &arg, out),
        "flow" => show_flow(l, &ix, &arg, out)?,
        "runs" => runs(l, &p, &ix, out),
        "java" => java(l, &p, &ix, out),
        _ => table(l, &ix, &arg, out),
    }
    Ok(ExitCode::SUCCESS)
}

/// 고칠 것이 남아 있으면 1로 끝난다. 에이전트나 CI에서 확인하는 데 쓴다.
fn tidy_files(
    l: Lang,
    p: &Project,
    only: &[String],
    base: &str,
    write: bool,
    all: bool,
    out: &mut String,
) -> Result<ExitCode, String> {
    let source = |f: &str| f.ends_with(".java") || f.ends_with(".kt");
    let wanted = |f: &str| source(f) && (only.is_empty() || only.iter().any(|o| o.trim_start_matches("./") == f));
    let mut files: Vec<String> = vec![];
    let mut old = Default::default();
    if all {
        files.extend(p.files.iter().map(|f| f.path.clone()).filter(|f| wanted(f)));
    } else {
        let b = git::base(&p.root, base).map_err(|e| e.text(l))?;
        let changed = git::changed(&p.root, &b).map_err(|e| e.text(l))?;
        files
            .extend(changed.into_iter().filter(|c| c.status != FileStatus::Deleted && wanted(&c.path)).map(|c| c.path));
        old = git::contents(&p.root, &b, &files).map_err(|e| e.text(l))?;
    }
    let mut left = false;
    for f in &files {
        let full = p.root.join(f);
        // UTF-8이 아닌 파일을 다시 쓰면 원본이 깨진다.
        let Ok(src) = std::fs::read_to_string(&full) else { continue };
        let rows = (!all).then(|| tidy::changed_rows(old.get(f).map(String::as_str).unwrap_or(""), &src));
        match tidy::file(&p.root, f, &src, rows.as_deref()) {
            Ok(new) if new == src => {}
            Ok(new) => {
                let n: u32 = tidy::changed_rows(&src, &new).iter().map(|r| r.end() - r.start() + 1).sum();
                out.push_str(&format!("{f}: {n} {}\n", l.pick("줄", "lines")));
                if write {
                    std::fs::write(&full, new).map_err(|e| format!("{f}: {e}"))?;
                } else {
                    left = true;
                }
            }
            Err(Failed::Syntax) => out.push_str(&format!(
                "{f}: {}\n",
                l.pick("구문을 다 읽지 못해 건너뜀", "skipped, could not parse all of it")
            )),
            Err(Failed::Changed) => {
                out.push_str(&format!("{f}: {}\n", l.pick("안전하지 않아 건너뜀", "skipped, not safe")))
            }
        }
    }
    Ok(if left { ExitCode::from(1) } else { ExitCode::SUCCESS })
}

/// 실행하지 않고 보여주기만 한다.
fn runs(l: Lang, p: &Project, ix: &Index, out: &mut String) {
    let found = run::find(p, ix, None);
    if found.configs.is_empty() {
        out.push_str(l.pick("실행 구성을 찾지 못했습니다\n", "No run configurations found\n"));
    }
    let work = std::env::temp_dir().join("beanlens");
    let servers = found.configs.iter().any(|c| matches!(c.kind, RunKind::Server(_)));
    let tomcats = if servers { run::server::installed(&p.root) } else { vec![] };
    for c in &found.configs {
        let mut c = c.clone();
        run::server::resolve(&mut c, p, None, &tomcats);
        let c = &c;
        let from = c.origin.label().unwrap_or(l.pick("소스에서 찾음", "found in source"));
        out.push_str(&format!("{}  ({from})\n", c.name));
        if let RunKind::Attach { host, port } = &c.kind {
            out.push_str(&format!("  {} {host}:{port}\n", l.pick("디버거 연결", "attach the debugger to")));
            continue;
        }
        match run::plan(c, p, None, &work, l) {
            Ok(plan) => {
                plan.steps.iter().for_each(|s| out.push_str(&format!("  $ {}\n", run::command_line(&s.argv))));
                plan.about.iter().for_each(|a| out.push_str(&format!("    {a}\n")));
            }
            Err(e) => out.push_str(&format!("  {}\n", run::error(l, &e))),
        }
    }
}

/// 실행할 때 어떤 자바를 왜 쓰는지
fn java(l: Lang, p: &Project, ix: &Index, out: &mut String) {
    let found = run::find(p, ix, None);
    let m = jdk::Machine::read(Some(&p.root));
    let c = found.selected.and_then(|i| found.configs.get(i));
    let n = jdk::need(c, p);
    let mut line = |k: &str, v: String| out.push_str(&format!("{k}: {v}\n"));
    match n.want {
        Some(v) => line(l.pick("프로젝트의 자바", "Project Java"), format!("{v}  ({})", n.from)),
        None => {
            line(l.pick("프로젝트의 자바", "Project Java"), l.pick("적힌 곳이 없음", "not written anywhere").into())
        }
    }
    line(
        l.pick("실행할 JDK", "JDK to run with"),
        match jdk::choose(&n, &m, None) {
            Ok(c) => match &c.jdk {
                Some(j) => {
                    let short =
                        c.warning.as_ref().map(|n| format!(", {} {}", l.pick("필요한 버전", "needs"), n.least()));
                    format!(
                        "{}  {}  ({}{})",
                        j.version,
                        j.home.display(),
                        jdk::reason(l, &c),
                        short.unwrap_or_default()
                    )
                }
                None => l.pick("지금 환경의 것", "whatever is current").into(),
            },
            Err(e) => run::error(l, &e),
        },
    );
    line(l.pick("찾은 JDK", "JDKs found"), m.installed.len().to_string());
    for j in &m.installed {
        let names: Vec<&str> = m.named.iter().filter(|(_, x)| x.home == j.home).map(|(k, _)| k.as_str()).collect();
        out.push_str(&format!("  {:<12} {}  {}\n", j.version, j.home.display(), names.join(", ")));
    }
    for o in ide::offers(p, &found, &m) {
        out.push_str(&format!("{}: {}\n", o.ide.label(), o.from.display()));
        let mut item = |k: &str, v: Option<String>| v.map(|v| out.push_str(&format!("  {k}: {v}\n"))).unwrap_or(());
        item(
            "JDK",
            o.java.map(|j| match j.jdk {
                Some(x) => format!("{}  {}", j.name, x.home.display()),
                None => format!("{}  ({})", j.name, l.pick("이 컴퓨터에 없음", "not on this computer")),
            }),
        );
        item(l.pick("실행 구성", "run configurations"), (!o.configs.is_empty()).then(|| o.configs.join(", ")));
        item("Gradle", o.gradle.map(|g| format!("{g:?}")));
        item("Maven", o.maven.map(|m| format!("{m:?}")));
        item(l.pick("인코딩", "encoding"), o.encoding);
    }
}

fn scan(l: Lang, p: &Project, ix: &Index, out: &mut String) {
    let count = |k: BeanKind| ix.beans.iter().filter(|b| b.kind == k).count();
    let (mut java, mut kt, mut partial) = (0, 0, vec![]);
    for f in &p.files {
        match &f.data {
            FileData::Source(l, s) => {
                match l {
                    beanlens_core::facts::Lang::Java => java += 1,
                    beanlens_core::facts::Lang::Kotlin => kt += 1,
                }
                if s.partial {
                    partial.push(&f.path);
                }
            }
            FileData::Mapper(m) if m.partial => partial.push(&f.path),
            _ => {}
        }
    }
    let mut line = |k: &str, v: String| out.push_str(&format!("{k}: {v}\n"));
    line(l.pick("프로젝트", "Project"), p.root.display().to_string());
    line(
        "Spring Boot",
        p.boot_version().unwrap_or_else(|| l.pick("빌드 파일에서 찾지 못함", "not found in build files").into()),
    );
    line(
        l.pick("파일", "Files"),
        format!("Java {java}, Kotlin {kt}, {} {}", l.pick("모듈", "modules"), p.modules().len()),
    );
    let kinds = [
        (l.pick("컨트롤러", "controllers"), BeanKind::Controller),
        (l.pick("서비스", "services"), BeanKind::Service),
        (l.pick("저장소", "repositories"), BeanKind::Repository),
        (l.pick("매퍼", "mappers"), BeanKind::Mapper),
        (l.pick("컴포넌트", "components"), BeanKind::Component),
        (l.pick("설정", "configurations"), BeanKind::Configuration),
        ("@Bean", BeanKind::Method),
    ];
    let kinds: Vec<_> = kinds.iter().map(|(n, k)| format!("{n} {}", count(*k))).collect();
    line("Bean", kinds.join(", "));
    let http = ix.entries.iter().filter(|e| e.kind == EntryKind::Http).count();
    line(
        l.pick("진입점", "Entry points"),
        format!("API {http}, {} {}", l.pick("기타", "other"), ix.entries.len() - http),
    );
    line(
        l.pick("쿼리", "Queries"),
        format!("{} ({} {})", ix.queries.len(), l.pick("엔티티", "entities"), ix.entities.len()),
    );
    if !partial.is_empty() {
        line(l.pick("일부만 읽은 파일", "Partly read files"), partial.len().to_string());
        for f in partial.iter().take(10) {
            out.push_str(&format!("  {f}\n"));
        }
    }
    for f in &p.skipped {
        out.push_str(&format!("{}: {f}\n", l.pick("너무 커서 읽지 않은 파일", "Skipped (too large)")));
    }
}

fn api(ix: &Index, q: &str, out: &mut String) {
    let q = q.to_lowercase();
    for e in &ix.entries {
        let name = ix.method_name(e.method);
        if q.is_empty() || e.label.to_lowercase().contains(&q) || name.to_lowercase().contains(&q) {
            let module = ix.module(e.method).map(|m| format!("[{m}] ")).unwrap_or_default();
            out.push_str(&format!(
                "{:<44} {module}{name}  {}:{}\n",
                e.label,
                ix.method_path(e.method),
                ix.method(e.method).line
            ));
        }
    }
}

fn find(ix: &Index, q: &str) -> Vec<(String, MethodId)> {
    let l = q.to_lowercase();
    let exact: Vec<_> =
        ix.entries.iter().filter(|e| e.label.to_lowercase() == l).map(|e| (e.label.clone(), e.method)).collect();
    if !exact.is_empty() {
        return exact;
    }
    let named: Vec<_> = ix
        .methods
        .ids()
        .filter(|m| ix.method_name(*m).to_lowercase() == l || ix.methods[*m].key.to_lowercase() == l)
        .map(|m| (ix.method_name(m), m))
        .collect();
    if !named.is_empty() {
        return named;
    }
    ix.entries.iter().filter(|e| e.label.to_lowercase().contains(&l)).map(|e| (e.label.clone(), e.method)).collect()
}

fn show_flow(l: Lang, ix: &Index, q: &str, out: &mut String) -> Result<(), String> {
    if q.is_empty() {
        return Err(l
            .pick(
                "대상을 적어 주세요. 예) beanlens flow 'GET /orders'",
                "give a target, e.g. beanlens flow 'GET /orders'",
            )
            .into());
    }
    let found = find(ix, q);
    if found.is_empty() {
        return Err(format!("{}: {q}", l.pick("해당하는 API나 메서드를 찾지 못했습니다", "no matching API or method")));
    }
    for (label, m) in found.iter().take(20) {
        out.push_str(&format!("{label}\n"));
        print_node(l, ix, &flow(ix, *m, &|_| false), 1, &|_| None, out);
        out.push('\n');
    }
    if found.len() > 20 {
        out.push_str(&format!("… +{}\n", found.len() - 20));
    }
    Ok(())
}

fn query_text(l: Lang, ix: &Index, q: QueryId) -> String {
    let q = &ix.queries[q];
    let mut s = format!("[{}]", text::query(l, q));
    if !q.notes.is_empty() {
        s.push_str(&format!("  ? {}", q.notes.iter().map(|n| text::note(l, n)).collect::<Vec<_>>().join(" / ")));
    }
    s
}

fn print_node(
    l: Lang,
    ix: &Index,
    n: &FlowNode,
    depth: usize,
    mark: &dyn Fn(Target) -> Option<Status>,
    out: &mut String,
) {
    let pad = "  ".repeat(depth);
    let unsure = if n.sure {
        ""
    } else {
        l.pick("  ? 구현체·오버로드 확인 필요", "  ? check implementation/overload")
    };
    let merged = n.merged_query(ix);
    let status = mark(n.target).or_else(|| merged.and_then(|q| mark(Target::Query(q))));
    let star = status.map(|s| format!("  ★{}", text::status(l, s))).unwrap_or_default();
    match n.target {
        Target::Method(m) => {
            let mut s = ix.method_name(m);
            if let Some(q) = merged {
                s.push_str(&format!("  {}", query_text(l, ix, q)));
            }
            if let Some(t) = ix.tx(m) {
                s.push_str(&format!("  {}", t.label()));
            }
            s.push_str(match n.cut {
                Some(Cut::Above) => l.pick("  (위와 같음)", "  (see above)"),
                Some(Cut::Deep) => l.pick("  (더 있음)", "  (goes deeper)"),
                None => "",
            });
            out.push_str(&format!("{pad}→ {s}{star}{unsure}  {}:{}\n", ix.method_path(m), ix.method(m).line));
        }
        Target::Query(q) => {
            let x = &ix.queries[q];
            out.push_str(&format!(
                "{pad}→ {}  {}{star}{unsure}  {}:{}\n",
                x.name,
                query_text(l, ix, q),
                ix.files[x.file].path,
                x.line
            ));
        }
    }
    if merged.is_none() {
        n.children.iter().for_each(|c| print_node(l, ix, c, depth + 1, mark, out));
    }
}

fn show_review(l: Lang, ix: &Index, r: &Review, out: &mut String) {
    let short = &r.base[..r.base.len().min(8)];
    let direct = r.impacts.iter().filter(|i| i.status != Status::Affected).count();
    out.push_str(&match l {
        Lang::Ko => format!(
            "기준 {short} · 바뀐 진입점 {direct} · 영향받는 진입점 {} · 확인할 곳 {}\n",
            r.impacts.len() - direct,
            r.hints.len()
        ),
        Lang::En => format!(
            "base {short} · entry points changed {direct} · affected {} · to check {}\n",
            r.impacts.len() - direct,
            r.hints.len()
        ),
    });
    if r.impacts.is_empty() && r.changes.is_empty() && r.others.is_empty() {
        out.push_str(l.pick("\n바뀐 것이 없습니다.\n", "\nNo changes.\n"));
        return;
    }
    if !r.hints.is_empty() {
        out.push_str(l.pick("\n■ 확인할 곳\n", "\n■ To check\n"));
        for h in &r.hints {
            out.push_str(&format!("  ! {}  {}:{}\n", text::hint(l, &h.hint), h.file, h.line));
        }
    }
    let marks: std::collections::HashMap<Target, Status> =
        r.changes.iter().filter_map(|c| c.target.map(|t| (t, c.status))).collect();
    let line = |i: usize| {
        let c = &r.changes[i];
        let d: Vec<_> = c.details.iter().map(|d| text::detail(l, d)).collect();
        let d = if d.is_empty() { String::new() } else { format!("  ({})", d.join(" / ")) };
        format!(
            "[{} {}] {}{d}  {}:{}\n",
            text::change_kind(l, c.kind),
            text::status(l, c.status),
            c.title,
            c.file,
            c.line
        )
    };
    if !r.impacts.is_empty() {
        out.push_str(l.pick("\n■ 진입점\n", "\n■ Entry points\n"));
        for i in &r.impacts {
            let module = i.module.as_ref().map(|m| format!("[{m}] ")).unwrap_or_default();
            let before = i.before.as_ref().map(|b| format!("  ← {b}")).unwrap_or_default();
            out.push_str(&format!("\n{} {module}{}{before}\n", text::status(l, i.status), i.label));
            if let Some(m) = i.method {
                let f = flow(ix, m, &|t| marks.contains_key(&t));
                print_node(l, ix, &f, 1, &|t| marks.get(&t).copied(), out);
            }
            // 흐름 안에 표시되지 않는 이유(타입, 설정, 지워진 메서드)
            for &c in i.reasons.iter().filter(|c| r.changes[**c].target.is_none()) {
                out.push_str(&format!("  · {}", line(c)));
            }
        }
    }
    let mut section = |title: &str, items: Vec<usize>| {
        if !items.is_empty() {
            out.push_str(&format!("\n■ {title}\n"));
            items.iter().for_each(|i| out.push_str(&format!("  {}", line(*i))));
        }
    };
    section(
        l.pick("진입점을 찾지 못한 변경 (직접 확인하세요)", "Changes with no known entry point (check yourself)"),
        r.unreached.clone(),
    );
    let of = |k: &[ChangeKind]| (0..r.changes.len()).filter(|i| k.contains(&r.changes[*i].kind)).collect::<Vec<_>>();
    section(l.pick("엔티티", "Entities"), of(&[ChangeKind::Entity]));
    section(l.pick("설정과 의존성", "Config and dependencies"), of(&[ChangeKind::Config, ChangeKind::Dependency]));
    if !r.others.is_empty() {
        out.push_str(l.pick("\n■ 그 밖의 파일\n", "\n■ Other files\n"));
        for o in &r.others {
            let s = match o.status {
                beanlens_core::git::FileStatus::Added => Status::Added,
                beanlens_core::git::FileStatus::Modified => Status::Changed,
                beanlens_core::git::FileStatus::Deleted => Status::Removed,
            };
            out.push_str(&format!("  [{} · {}] {}\n", text::other_reason(l, o.reason), text::status(l, s), o.path));
        }
    }
}

fn table(l: Lang, ix: &Index, name: &str, out: &mut String) {
    let mut all: Vec<&str> = ix.queries.iter().flat_map(|q| q.tables.iter().map(String::as_str)).collect();
    all.sort_by_key(|t| t.to_lowercase());
    all.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    for t in all.iter().filter(|t| name.is_empty() || t.eq_ignore_ascii_case(name)) {
        let qs: Vec<QueryId> =
            ix.queries.ids().filter(|q| ix.queries[*q].tables.iter().any(|x| x.eq_ignore_ascii_case(t))).collect();
        if name.is_empty() {
            let w = qs.iter().filter(|q| ix.queries[**q].write).count();
            out.push_str(&format!(
                "{t}: {} {}, {} {w}\n",
                l.pick("읽기", "read"),
                qs.len() - w,
                l.pick("쓰기", "write")
            ));
            continue;
        }
        out.push_str(&format!("{t}\n"));
        for q in qs {
            let x = &ix.queries[q];
            out.push_str(&format!("  {}  {}  {}:{}\n", x.name, query_text(l, ix, q), ix.files[x.file].path, x.line));
            let hit = beanlens_core::flow::reaching(ix, &[Target::Query(q)]);
            for e in ix.entries.iter().filter(|e| hit.contains(&e.method)) {
                out.push_str(&format!("      ← {}\n", e.label));
            }
        }
    }
}
