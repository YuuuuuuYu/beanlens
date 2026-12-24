//! 화면과 명령줄이 함께 쓰는 문구. 한국어와 영어.

use crate::index::{EntryKind, Note, Query};
use crate::review::{ChangeKind, Detail, Hint, OtherReason, Status};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Ko,
    En,
}

impl Lang {
    /// `BEANLENS_LANG`, 그다음 시스템 언어. 한국어가 아니면 영어.
    pub fn detect() -> Self {
        let v = ["BEANLENS_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
            // 아이콘으로 실행하거나 Windows에서는 환경 변수가 없다.
            .or_else(sys_locale::get_locale)
            .unwrap_or_default();
        if v.starts_with("ko") { Lang::Ko } else { Lang::En }
    }

    pub fn pick<T>(self, ko: T, en: T) -> T {
        match self {
            Lang::Ko => ko,
            Lang::En => en,
        }
    }
}

pub fn status(l: Lang, s: Status) -> &'static str {
    match s {
        Status::Added => l.pick("추가", "added"),
        Status::Removed => l.pick("삭제", "removed"),
        Status::Changed => l.pick("변경", "changed"),
        Status::Affected => l.pick("영향", "affected"),
    }
}

pub fn change_kind(l: Lang, k: ChangeKind) -> &'static str {
    match k {
        ChangeKind::Method => l.pick("메서드", "method"),
        ChangeKind::Query => l.pick("쿼리", "query"),
        ChangeKind::Type => l.pick("타입", "type"),
        ChangeKind::Entity => l.pick("엔티티", "entity"),
        ChangeKind::Config => l.pick("설정", "config"),
        ChangeKind::Dependency => l.pick("의존성", "dependency"),
    }
}

pub fn entry_kind(l: Lang, k: EntryKind) -> &'static str {
    match k {
        EntryKind::Http => "API",
        EntryKind::Common => l.pick("공통 처리", "cross-cutting"),
        EntryKind::Graphql => "GraphQL",
        EntryKind::Message => l.pick("메시지", "message"),
        EntryKind::Event => l.pick("이벤트", "event"),
        EntryKind::Schedule => l.pick("스케줄", "schedule"),
        EntryKind::Startup => l.pick("시작 시", "startup"),
    }
}

pub fn other_reason(l: Lang, r: OtherReason) -> &'static str {
    match r {
        OtherReason::FormatOnly => l.pick("서식·주석만", "format/comments only"),
        OtherReason::Test => l.pick("테스트", "test"),
        OtherReason::Other => l.pick("기타", "other"),
    }
}

pub fn note(l: Lang, n: &Note) -> String {
    match n {
        Note::DynamicSql(t) => format!("{}({})", l.pick("동적 SQL", "dynamic SQL"), t.join(", ")),
        Note::Substitution(s) => format!("${{}} {}: {}", l.pick("치환", "substitution"), s.join(", ")),
        Note::MissingInclude(s) => format!("{}: {}", l.pick("찾지 못한 include", "missing include"), s.join(", ")),
        Note::BuiltString => l.pick("문자열을 이어 붙인 SQL", "SQL built from strings").into(),
    }
}

pub fn query(l: Lang, q: &Query) -> String {
    let rw = if q.write { l.pick("쓰기", "write") } else { l.pick("읽기", "read") };
    format!("{} {rw}: {}", q.origin.label(), if q.tables.is_empty() { "?".into() } else { q.tables.join(", ") })
}

pub fn detail(l: Lang, d: &Detail) -> String {
    let none = l.pick("없음", "none");
    let opt = |v: &Option<String>| v.clone().unwrap_or_else(|| none.into());
    let list = |v: &[String]| if v.is_empty() { none.to_string() } else { v.join(", ") };
    match d {
        Detail::Signature { before, after } => format!("{}: {before} → {after}", l.pick("인자·반환", "signature")),
        Detail::Tx { before, after } => {
            format!("{}: {} → {}", l.pick("트랜잭션", "transaction"), opt(before), opt(after))
        }
        Detail::Tables { before, after } => {
            format!("{}: {} → {}", l.pick("테이블", "tables"), list(before), list(after))
        }
        Detail::Table { before, after } => format!("{}: {before} → {after}", l.pick("테이블", "table")),
        Detail::FieldAdded { name } => format!("{}: {name}", l.pick("필드 추가", "field added")),
        Detail::FieldRemoved { name } => format!("{}: {name}", l.pick("필드 삭제", "field removed")),
        Detail::FieldChanged { name, before, after } if before != after => {
            format!("{}: {name} ({before} → {after})", l.pick("필드 변경", "field changed"))
        }
        Detail::FieldChanged { name, .. } => format!("{}: {name}", l.pick("필드 변경", "field changed")),
        Detail::Declaration => {
            l.pick("선언(애너테이션·상속) 변경", "declaration (annotations/supertypes) changed").into()
        }
        Detail::Value { profile, before, after } => {
            let p = profile.as_ref().map(|p| format!("[{p}] ")).unwrap_or_default();
            match (before, after) {
                (None, None) => p,
                (None, Some(a)) => format!("{p}{a}"),
                (Some(b), None) => format!("{p}{b}"),
                (Some(b), Some(a)) if b == a => format!("{p}{}", l.pick("값이 바뀜(가림)", "value changed (hidden)")),
                (Some(b), Some(a)) => format!("{p}{b} → {a}"),
            }
        }
        Detail::Sql { .. } => l.pick("SQL 변경", "SQL changed").into(),
    }
}

pub fn hint(l: Lang, h: &Hint) -> String {
    match h {
        Hint::SelfInvocation { caller, callee } => format!(
            "{}: {caller} → {callee}",
            l.pick(
                "같은 클래스 안의 호출이라 @Transactional이 적용되지 않습니다",
                "@Transactional has no effect on a call within the same class"
            )
        ),
        Hint::WriteInReadOnly { method, queries } => format!(
            "{}: {method} → {}",
            l.pick("읽기 전용 트랜잭션에서 쓰기 쿼리에 닿습니다", "A read-only transaction reaches write queries"),
            queries.join(", ")
        ),
        Hint::Substitution { query, names } => format!(
            "{}: {query} (${{{}}})",
            l.pick(
                "값이 그대로 SQL에 들어갑니다. 외부 입력이 오는지 확인하세요",
                "The value is pasted into the SQL as is. Check whether it can carry user input"
            ),
            names.join("}, ${")
        ),
        Hint::NoWhere { query } => format!("{}: {query}", l.pick("WHERE 조건이 없습니다", "No WHERE clause")),
        Hint::TxRemoved { method, query } => format!(
            "{}: {method} → {query}",
            l.pick(
                "트랜잭션이 사라졌는데 쓰기 쿼리에 닿습니다",
                "The transaction is gone but a write query is still reached"
            )
        ),
        Hint::SecretInConfig { key } => {
            format!("{}: {key}", l.pick("비밀 값이 직접 적혀 있습니다", "A secret is written in plain text"))
        }
        Hint::PartialFile { path } => format!(
            "{}: {path}",
            l.pick(
                "파일 일부를 읽지 못해 빠진 변경이 있을 수 있습니다",
                "Part of this file could not be read, so changes may be missing"
            )
        ),
    }
}
