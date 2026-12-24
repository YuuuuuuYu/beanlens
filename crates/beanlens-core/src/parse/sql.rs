//! SQL에서 테이블 이름만 가볍게 찾는다. 문법을 완전히 해석하지는 않는다.

use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Sym(char),
}

fn lex(sql: &str) -> Vec<Tok> {
    let c: Vec<char> = sql.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '-' if c.get(i + 1) == Some(&'-') => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            '/' if c.get(i + 1) == Some(&'*') => {
                i += 2;
                while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) {
                    i += 1;
                }
                i += 2;
            }
            '\'' => {
                i += 1;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                i += 1;
                out.push(Tok::Sym('\''));
            }
            // MyBatis 자리표시자는 값이거나(#) 문자열 치환이다($).
            '#' | '$' if c.get(i + 1) == Some(&'{') => {
                let dollar = c[i] == '$';
                let s = i;
                while i < c.len() && c[i] != '}' {
                    i += 1;
                }
                i += 1;
                out.push(if dollar { Tok::Word(c[s..i.min(c.len())].iter().collect()) } else { Tok::Sym('?') });
            }
            ch if ch.is_alphanumeric() || matches!(ch, '_' | '"' | '`' | '[' | '$') => {
                let mut w = String::new();
                while i < c.len() {
                    match c[i] {
                        q @ ('"' | '`') => {
                            i += 1;
                            while i < c.len() && c[i] != q {
                                w.push(c[i]);
                                i += 1;
                            }
                            i += 1;
                        }
                        '[' => i += 1,
                        ']' => i += 1,
                        '$' if c.get(i + 1) == Some(&'{') => {
                            while i < c.len() && c[i] != '}' {
                                w.push(c[i]);
                                i += 1;
                            }
                            w.push('}');
                            i += 1;
                        }
                        x if x.is_alphanumeric() || matches!(x, '_' | '.' | '$') => {
                            w.push(x);
                            i += 1;
                        }
                        _ => break,
                    }
                }
                if !w.is_empty() {
                    out.push(Tok::Word(w));
                }
            }
            ch if ch.is_whitespace() => i += 1,
            ch => {
                out.push(Tok::Sym(ch));
                i += 1;
            }
        }
    }
    out
}

const NOT_ALIAS: &[&str] = &[
    "where",
    "join",
    "inner",
    "left",
    "right",
    "full",
    "outer",
    "cross",
    "natural",
    "on",
    "using",
    "group",
    "order",
    "having",
    "limit",
    "union",
    "set",
    "values",
    "select",
    "for",
    "connect",
    "start",
    "with",
    "offset",
    "fetch",
    "when",
    "and",
    "or",
    "minus",
    "except",
    "intersect",
    "straight_join",
    "partition",
    "use",
    "force",
    "ignore",
    "returning",
    "default",
    "window",
];

/// SQL이 건드리는 테이블. `${}`로 이름을 만드는 경우 그대로 `${...}`가 들어 있다.
pub fn tables(sql: &str) -> Vec<String> {
    let t = lex(sql);
    let word = |i: usize| match t.get(i) {
        Some(Tok::Word(w)) => Some(w.as_str()),
        _ => None,
    };
    let lower = |i: usize| word(i).map(|w| w.to_ascii_lowercase()).unwrap_or_default();
    let is = |i: usize, s: &str| word(i).is_some_and(|w| w.eq_ignore_ascii_case(s));
    // `Order`, `Group`은 흔한 테이블·엔티티 이름이다. `BY`가 따라올 때만 예약어로 본다.
    let keyword = |i: usize| match lower(i).as_str() {
        "order" | "group" | "connect" | "partition" => is(i + 1, "by"),
        "start" => is(i + 1, "with"),
        w => NOT_ALIAS.contains(&w),
    };

    // WITH 이름은 테이블이 아니다.
    let mut cte = BTreeSet::new();
    for i in 0..t.len() {
        if is(i + 1, "as") && t.get(i + 2) == Some(&Tok::Sym('(')) && is(i + 3, "select") {
            cte.insert(lower(i));
        }
    }

    let mut out: Vec<String> = vec![];
    let mut add = |name: &str| {
        let l = name.to_ascii_lowercase();
        if l == "dual" || cte.contains(&l) || l.starts_with(|c: char| c.is_ascii_digit()) {
            return;
        }
        if !out.iter().any(|x| x.eq_ignore_ascii_case(name)) {
            out.push(name.to_string());
        }
    };
    // `EXTRACT(YEAR FROM x)`의 FROM은 테이블 앞이 아니다.
    let mut parens: Vec<bool> = vec![];
    let mut i = 0;
    while i < t.len() {
        match &t[i] {
            Tok::Sym('(') => {
                let f = if i > 0 { lower(i - 1) } else { String::new() };
                parens.push(matches!(f.as_str(), "extract" | "trim" | "substring" | "overlay" | "position"));
            }
            Tok::Sym(')') => {
                parens.pop();
            }
            Tok::Word(w) => {
                let in_fn = parens.last() == Some(&true);
                match w.to_ascii_lowercase().as_str() {
                    "from" | "using" if !in_fn => {
                        // `FROM a x, b y` 처럼 쉼표로 이어진 목록도 읽는다.
                        let mut j = i + 1;
                        loop {
                            while is(j, "only") || is(j, "lateral") {
                                j += 1;
                            }
                            match word(j) {
                                Some(n) if !keyword(j) => {
                                    // 함수 호출은 테이블이 아니다.
                                    if t.get(j + 1) != Some(&Tok::Sym('(')) {
                                        add(n);
                                    }
                                    j += 1;
                                    if is(j, "as") {
                                        j += 1;
                                    }
                                    if word(j).is_some() && !keyword(j) {
                                        j += 1;
                                    }
                                }
                                _ if t.get(j) == Some(&Tok::Sym('(')) => {
                                    // 하위 쿼리는 바깥 반복에서 따로 읽는다. 닫는 괄호 뒤의 쉼표만 확인한다.
                                    let mut depth = 0;
                                    while j < t.len() {
                                        match t[j] {
                                            Tok::Sym('(') => depth += 1,
                                            Tok::Sym(')') => {
                                                depth -= 1;
                                                if depth == 0 {
                                                    break;
                                                }
                                            }
                                            _ => {}
                                        }
                                        j += 1;
                                    }
                                    j += 1;
                                    if is(j, "as") {
                                        j += 1;
                                    }
                                    if word(j).is_some() && !keyword(j) {
                                        j += 1;
                                    }
                                }
                                _ => break,
                            }
                            if t.get(j) == Some(&Tok::Sym(',')) {
                                j += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    "join" | "into" => {
                        // JPQL의 `join fetch o.items`
                        let k = if is(i + 1, "fetch") { i + 2 } else { i + 1 };
                        if let Some(n) = word(k)
                            && !is(k, "select")
                            && !is(k, "lateral")
                        {
                            add(n);
                        }
                    }
                    "update" => {
                        let prev = if i > 0 { lower(i - 1) } else { String::new() };
                        if !matches!(prev.as_str(), "for" | "key" | "do" | "then" | "on")
                            && let Some(n) = word(i + 1)
                            && !is(i + 1, "set")
                        {
                            add(n);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// `${name}` 치환에 쓰인 이름들
pub fn substitutions(sql: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = sql;
    while let Some(i) = rest.find("${") {
        rest = &rest[i + 2..];
        let Some(e) = rest.find('}') else { break };
        let n = rest[..e].trim().to_string();
        if !out.contains(&n) {
            out.push(n);
        }
        rest = &rest[e..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> String {
        tables(s).join(",")
    }

    #[test]
    fn finds_tables() {
        assert_eq!(
            t("select * from orders o join order_item i on o.id=i.oid where a in (select id from member)"),
            "orders,order_item,member"
        );
        // 오라클식 쉼표 조인
        assert_eq!(
            t("SELECT a.x FROM TB_ORD a, TB_CUST b , (SELECT 1 FROM TB_SUB) c, TB_LAST WHERE a.id=b.id(+)"),
            "TB_ORD,TB_CUST,TB_LAST,TB_SUB"
        );
        assert_eq!(t("insert into log(a) values (#{a}) on duplicate key update a = 1"), "log");
        assert_eq!(t("update `orders` set a=1"), "orders");
        assert_eq!(t("delete from s.orders where 1=1"), "s.orders");
        assert_eq!(t("merge into t1 a using t2 b on (a.id=b.id) when matched then update set a.x=1"), "t1,t2");
        assert_eq!(t("select seq.nextval from dual"), "");
        assert_eq!(t("select x from a for update"), "a");
        assert_eq!(t("select o from Order o left join fetch o.items"), "Order,o.items");
        assert_eq!(t("select o from Order o order by o.id"), "Order");
        assert_eq!(t("select * from Order order by id"), "Order");
    }

    #[test]
    fn skips_things_that_look_like_tables() {
        assert_eq!(t("with r as (select * from base) select * from r"), "base");
        assert_eq!(t("select extract(year from created_at) from orders"), "orders");
        assert_eq!(t("select 'from fake' -- from fake2\n from real_t /* from fake3 */"), "real_t");
        assert_eq!(t("select * from generate_series(1,2)"), "");
        assert_eq!(t("select * from a join b using (id)"), "a,b");
    }

    #[test]
    fn dynamic_names() {
        assert_eq!(t("select * from ${table} where a = #{b}"), "${table}");
        assert_eq!(t("select * from log_${ym} x"), "log_${ym}");
        assert_eq!(substitutions("order by ${col} ${dir} ${col}"), ["col", "dir"]);
    }
}
