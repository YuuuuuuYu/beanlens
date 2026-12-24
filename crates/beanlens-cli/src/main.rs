use beanlens_core::flow::{FlowNode, flow};
use beanlens_core::index::{BeanKind, EntryKind, Index, Note, Target};
use beanlens_core::project::{FileData, Project};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "\
beanlens - Spring 프로젝트를 실행하지 않고 읽어서 구조와 변경을 보여줍니다

사용법: beanlens <명령> [인자] [-C <프로젝트 폴더>]

  scan               프로젝트 요약
  api [검색어]       API와 진입점 목록
  flow <대상>        API나 메서드에서 쿼리·테이블까지의 흐름
                     예) beanlens flow 'POST /orders'
                         beanlens flow OrderService.create
  table [이름]       테이블을 쓰는 쿼리와 그 쿼리에 닿는 API

  -C <폴더>          프로젝트 폴더 (기본: 현재 폴더)
  -h, --help         도움말
  -V, --version      버전
";

fn main() -> ExitCode {
    let mut out = String::new();
    let r = run(&mut out);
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

fn run(out: &mut String) -> Result<ExitCode, String> {
    let mut args: Vec<String> = vec![];
    let mut dir = PathBuf::from(".");
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "-C" => dir = it.next().ok_or("-C 뒤에 폴더를 적어 주세요")?.into(),
            "-h" | "--help" => {
                out.push_str(HELP);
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
        out.push_str(HELP);
        return Ok(ExitCode::SUCCESS);
    };
    if !matches!(cmd.as_str(), "scan" | "api" | "flow" | "table") {
        return Err(format!("모르는 명령입니다: {cmd} (beanlens --help 참고)"));
    }
    let p = Project::open(&dir).map_err(|e| format!("{}: 폴더를 열 수 없습니다 ({e})", dir.display()))?;
    let ix = Index::build(&p);
    let arg = args.get(1..).unwrap_or_default().join(" ");
    match cmd.as_str() {
        "scan" => scan(&p, &ix, out),
        "api" => api(&ix, &arg, out),
        "flow" => show_flow(&ix, &arg, out)?,
        _ => table(&ix, &arg, out),
    }
    Ok(ExitCode::SUCCESS)
}

fn scan(p: &Project, ix: &Index, out: &mut String) {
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
    line("프로젝트", p.root.display().to_string());
    line("Spring Boot", p.boot_version().unwrap_or_else(|| "빌드 파일에서 찾지 못함".into()));
    line("파일", format!("Java {java}, Kotlin {kt}, 모듈 {}", p.modules().len()));
    line(
        "Bean",
        format!(
            "컨트롤러 {}, 서비스 {}, 저장소 {}, 매퍼 {}, 컴포넌트 {}, 설정 {}, @Bean {}",
            count(BeanKind::Controller),
            count(BeanKind::Service),
            count(BeanKind::Repository),
            count(BeanKind::Mapper),
            count(BeanKind::Component),
            count(BeanKind::Configuration),
            count(BeanKind::Method)
        ),
    );
    let http = ix.entries.iter().filter(|e| e.kind == EntryKind::Http).count();
    line("진입점", format!("API {http}, 기타 {}", ix.entries.len() - http));
    line("쿼리", format!("{} (엔티티 {})", ix.queries.len(), ix.entities.len()));
    if !partial.is_empty() {
        line("일부만 읽은 파일", format!("{}", partial.len()));
        for f in partial.iter().take(10) {
            out.push_str(&format!("  {f}\n"));
        }
    }
    for f in &p.skipped {
        out.push_str(&format!("너무 커서 읽지 않은 파일: {f}\n"));
    }
}

fn api(ix: &Index, q: &str, out: &mut String) {
    let q = q.to_lowercase();
    for e in &ix.entries {
        let name = ix.method_name(e.method);
        if q.is_empty() || e.label.to_lowercase().contains(&q) || name.to_lowercase().contains(&q) {
            let module = ix.module(e.method).map(|m| format!("[{m}] ")).unwrap_or_default();
            out.push_str(&format!("{:<44} {module}{name}  {}:{}\n", e.label, ix.method_path(e.method), ix.method(e.method).line));
        }
    }
}

fn find(ix: &Index, q: &str) -> Vec<(String, usize)> {
    let l = q.to_lowercase();
    let exact: Vec<_> = ix.entries.iter().filter(|e| e.label.to_lowercase() == l).map(|e| (e.label.clone(), e.method)).collect();
    if !exact.is_empty() {
        return exact;
    }
    let named: Vec<_> = (0..ix.methods.len())
        .filter(|m| ix.method_name(*m).to_lowercase() == l || ix.methods[*m].key.to_lowercase() == l)
        .map(|m| (ix.method_name(m), m))
        .collect();
    if !named.is_empty() {
        return named;
    }
    ix.entries.iter().filter(|e| e.label.to_lowercase().contains(&l)).map(|e| (e.label.clone(), e.method)).collect()
}

fn show_flow(ix: &Index, q: &str, out: &mut String) -> Result<(), String> {
    if q.is_empty() {
        return Err("대상을 적어 주세요. 예) beanlens flow 'GET /orders'".into());
    }
    let found = find(ix, q);
    if found.is_empty() {
        return Err(format!("'{q}'에 해당하는 API나 메서드를 찾지 못했습니다"));
    }
    for (label, m) in found.iter().take(20) {
        out.push_str(&format!("{label}\n"));
        print_node(ix, &flow(ix, *m, &|_| false), 1, out);
        out.push('\n');
    }
    if found.len() > 20 {
        out.push_str(&format!("… {}개 더 있습니다. 검색어를 좁혀 주세요.\n", found.len() - 20));
    }
    Ok(())
}

fn note(n: &Note) -> String {
    match n {
        Note::DynamicSql(t) => format!("동적 SQL({})", t.join(", ")),
        Note::Substitution(s) => format!("${{}} 치환: {}", s.join(", ")),
        Note::MissingInclude(s) => format!("찾지 못한 include: {}", s.join(", ")),
        Note::BuiltString => "문자열을 이어 붙인 SQL".into(),
    }
}

fn query_text(ix: &Index, q: usize) -> String {
    let q = &ix.queries[q];
    let mut s = format!("[{} {}] {}", q.origin.label(), if q.write { "쓰기" } else { "읽기" }, q.tables.join(", "));
    if !q.notes.is_empty() {
        s.push_str(&format!("  ? {}", q.notes.iter().map(note).collect::<Vec<_>>().join(" / ")));
    }
    s
}

fn print_node(ix: &Index, n: &FlowNode, depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth);
    let unsure = if n.sure { "" } else { "  ? 구현체·오버로드 확인 필요" };
    let merged = n.merged_query(ix);
    match n.target {
        Target::Method(m) => {
            let mut s = ix.method_name(m);
            if let Some(q) = merged {
                s.push_str(&format!("  {}", query_text(ix, q)));
            }
            if let Some(t) = ix.tx(m) {
                s.push_str(&format!("  {}", t.label()));
            }
            if n.repeated {
                s.push_str("  (위와 같음)");
            }
            out.push_str(&format!("{pad}→ {s}{unsure}  {}:{}\n", ix.method_path(m), ix.method(m).line));
        }
        Target::Query(q) => {
            let x = &ix.queries[q];
            out.push_str(&format!("{pad}→ {}  {}{unsure}  {}:{}\n", x.name, query_text(ix, q), ix.files[x.file].path, x.line));
        }
    }
    if merged.is_none() {
        n.children.iter().for_each(|c| print_node(ix, c, depth + 1, out));
    }
}

fn table(ix: &Index, name: &str, out: &mut String) {
    let mut all: Vec<&str> = ix.queries.iter().flat_map(|q| q.tables.iter().map(String::as_str)).collect();
    all.sort_by_key(|t| t.to_lowercase());
    all.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    for t in all.iter().filter(|t| name.is_empty() || t.eq_ignore_ascii_case(name)) {
        let qs: Vec<usize> =
            (0..ix.queries.len()).filter(|q| ix.queries[*q].tables.iter().any(|x| x.eq_ignore_ascii_case(t))).collect();
        if name.is_empty() {
            let w = qs.iter().filter(|q| ix.queries[**q].write).count();
            out.push_str(&format!("{t}: 읽기 {}, 쓰기 {w}\n", qs.len() - w));
            continue;
        }
        out.push_str(&format!("{t}\n"));
        for q in qs {
            let x = &ix.queries[q];
            out.push_str(&format!("  {}  {}  {}:{}\n", x.name, query_text(ix, q), ix.files[x.file].path, x.line));
            let hit = beanlens_core::flow::reaching(ix, &[Target::Query(q)]);
            for e in ix.entries.iter().filter(|e| hit.contains(&e.method)) {
                out.push_str(&format!("      ← {}\n", e.label));
            }
        }
    }
}
