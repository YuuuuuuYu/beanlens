//! MyBatis 매퍼 XML과 이전 iBATIS sqlMap XML.

use super::sql;
use crate::facts::fingerprint;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

#[derive(Debug, Clone, Default)]
pub struct MapperFacts {
    pub namespace: String,
    /// 이전 iBATIS 형식(`<sqlMap>`)
    pub legacy: bool,
    pub statements: Vec<Statement>,
    pub fragments: Vec<Statement>,
    pub partial: bool,
    /// 공백과 주석을 뺀 파일 전체의 지문(resultMap 포함)
    pub fp: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Statement {
    pub id: String,
    /// `select`, `insert`, `update`, `delete`, `procedure`, 조각이면 `sql`
    pub kind: String,
    pub database_id: Option<String>,
    pub parts: Vec<Part>,
    /// 조건에 따라 SQL이 달라지는 태그
    pub dynamic: Vec<String>,
    pub line: u32,
    pub end_line: u32,
    pub fp: u64,
}

#[derive(Debug, Clone)]
pub enum Part {
    Text(String),
    Include(String),
}

const STATEMENTS: &[&str] = &["select", "insert", "update", "delete", "procedure", "statement", "sql"];
const DYNAMIC: &[&str] = &["if", "choose", "when", "otherwise", "foreach", "bind", "dynamic", "iterate"];

/// 매퍼 XML이 아니면 `None`
pub fn parse(src: &str) -> Option<MapperFacts> {
    if !src.contains("<mapper") && !src.contains("<sqlMap") {
        return None;
    }
    let starts: Vec<usize> = std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let line_at = |pos: usize| starts.partition_point(|s| *s <= pos) as u32;

    let mut r = Reader::from_str(src);
    let mut m = MapperFacts::default();
    let mut root = false;
    let mut cur: Option<(Statement, Vec<String>)> = None;
    let mut all: Vec<String> = vec![];
    loop {
        let before = r.buffer_position() as usize;
        let ev = match r.read_event() {
            Ok(e) => e,
            Err(_) => {
                m.partial = true;
                break;
            }
        };
        let empty = matches!(ev, Event::Empty(_));
        match ev {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => {
                let name = e.name().as_ref().to_string();
                all.push(format!("<{name} {}", attrs(&e)));
                if !root {
                    if name != "mapper" && name != "sqlMap" {
                        return None;
                    }
                    root = true;
                    m.legacy = name == "sqlMap";
                    m.namespace = attr(&e, "namespace").unwrap_or_default();
                    continue;
                }
                match &mut cur {
                    None if STATEMENTS.contains(&name.as_str()) => {
                        let s = Statement {
                            id: attr(&e, "id").unwrap_or_default(),
                            kind: name.clone(),
                            database_id: attr(&e, "databaseId"),
                            line: line_at(before),
                            end_line: line_at(before),
                            ..Default::default()
                        };
                        let toks = vec![name, attrs(&e)];
                        if empty {
                            push(&mut m, s, toks);
                        } else {
                            cur = Some((s, toks));
                        }
                    }
                    Some((s, toks)) => {
                        toks.push(format!("<{name}"));
                        toks.push(attrs(&e));
                        if name == "include" {
                            s.parts.push(Part::Include(attr(&e, "refid").unwrap_or_default()));
                        } else if DYNAMIC.contains(&name.as_str()) || name.starts_with("is") {
                            if !s.dynamic.contains(&name) {
                                s.dynamic.push(name);
                            }
                        } else if name == "where" || name == "set" {
                            s.parts.push(Part::Text(format!(" {name} ")));
                        }
                    }
                    None => {}
                }
            }
            Event::End(e) => {
                let name = e.name().as_ref().to_string();
                all.push(format!("</{name}"));
                if let Some((s, toks)) = &mut cur {
                    if name == s.kind {
                        let (mut s, toks) = cur.take().unwrap();
                        s.end_line = line_at(r.buffer_position().saturating_sub(1) as usize);
                        push(&mut m, s, toks);
                    } else {
                        toks.push(format!("</{name}"));
                        s.parts.push(Part::Text(" ".into()));
                    }
                }
            }
            Event::Text(t) => {
                all.extend(t.xml10_content().split_whitespace().map(str::to_string));
                add_text(&mut cur, &t.xml10_content())
            }
            Event::CData(t) => {
                all.extend(t.xml10_content().split_whitespace().map(str::to_string));
                add_text(&mut cur, &t.xml10_content())
            }
            Event::GeneralRef(t) => {
                let s = match t.as_ref() {
                    // 숫자 참조 등은 SQL에서 의미가 거의 없다.
                    "lt" => "<",
                    "gt" => ">",
                    "amp" => "&",
                    "quot" => "\"",
                    "apos" => "'",
                    _ => " ",
                };
                all.push(t.as_ref().to_string());
                add_text(&mut cur, s);
            }
            _ => {}
        }
    }
    m.partial |= cur.is_some();
    m.fp = fingerprint(all.iter().map(String::as_str));
    root.then_some(m)
}

fn push(m: &mut MapperFacts, mut s: Statement, toks: Vec<String>) {
    s.fp = fingerprint(toks.iter().map(String::as_str));
    if s.kind == "sql" { m.fragments.push(s) } else { m.statements.push(s) }
}

fn add_text(cur: &mut Option<(Statement, Vec<String>)>, t: &str) {
    if let Some((s, toks)) = cur {
        toks.extend(t.split_whitespace().map(str::to_string));
        s.parts.push(Part::Text(t.to_string()));
    }
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .map(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map(|v| v.into_owned()).unwrap_or_default())
}

fn attrs(e: &BytesStart) -> String {
    let mut v: Vec<String> = e.attributes().flatten().map(|a| format!("{}={}", a.key.as_ref(), a.value)).collect();
    v.sort();
    v.join(" ")
}

impl MapperFacts {
    /// `<include>`를 풀어 넣은 SQL. 다른 매퍼의 조각은 `find`로 찾는다.
    pub fn sql<'a>(&'a self, s: &'a Statement, find: &dyn Fn(&str) -> Option<&'a Statement>) -> ResolvedSql {
        let mut out = ResolvedSql { dynamic: s.dynamic.clone(), ..Default::default() };
        self.expand(s, find, &mut out, 0);
        // iBATIS는 `$name$`로 치환한다.
        if self.legacy {
            let mut it = out.text.split('$').collect::<Vec<_>>();
            if it.len() > 2 {
                let mut text = it.remove(0).to_string();
                for (i, p) in it.iter().enumerate() {
                    text.push_str(if i % 2 == 0 { "${" } else { "}" });
                    text.push_str(p);
                }
                out.text = text;
            }
        }
        out.substitutions = sql::substitutions(&out.text);
        out
    }

    fn expand<'a>(
        &'a self,
        s: &'a Statement,
        find: &dyn Fn(&str) -> Option<&'a Statement>,
        out: &mut ResolvedSql,
        depth: usize,
    ) {
        for p in &s.parts {
            match p {
                Part::Text(t) => out.text.push_str(t),
                Part::Include(id) => {
                    let local = self.fragments.iter().find(|f| f.id == *id);
                    match local.or_else(|| find(id)) {
                        Some(f) if depth < 8 => {
                            out.fragments.push(f.fp);
                            out.dynamic.extend(f.dynamic.iter().cloned());
                            out.text.push(' ');
                            self.expand(f, find, out, depth + 1);
                            out.text.push(' ');
                        }
                        _ => out.missing.push(id.clone()),
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ResolvedSql {
    pub text: String,
    pub dynamic: Vec<String>,
    pub substitutions: Vec<String>,
    /// 찾지 못한 `<include>`
    pub missing: Vec<String>,
    /// 포함한 조각의 지문. 조각만 바뀌어도 이 SQL이 바뀐 것으로 본다.
    pub fragments: Vec<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const X: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE mapper PUBLIC "-//mybatis.org//DTD Mapper 3.0//EN" "http://mybatis.org/dtd/mybatis-3-mapper.dtd">
<mapper namespace="com.ex.OrderMapper">
  <sql id="cols">id, name</sql>
  <!-- <select id="old">select 1 from old_table</select> -->
  <select id="find" resultType="Order">
    select <include refid="cols"/> from orders o
    <where>
      <if test="a != null">and a &lt; #{a}</if>
    </where>
    order by ${sort}
  </select>
  <insert id="add"><![CDATA[ insert into orders (id) values (#{id}) ]]></insert>
</mapper>"#;

    #[test]
    fn reads_mapper() {
        let m = parse(X).unwrap();
        assert_eq!(m.namespace, "com.ex.OrderMapper");
        assert_eq!(m.statements.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["find", "add"]);
        assert_eq!((m.statements[0].line, m.statements[0].end_line), (6, 12));
        let r = m.sql(&m.statements[0], &|_| None);
        assert!(r.text.contains("id, name") && r.text.contains("a < #{a}"), "{}", r.text);
        assert_eq!(r.dynamic, ["if"]);
        assert_eq!(r.substitutions, ["sort"]);
        assert_eq!(sql::tables(&r.text), ["orders"]);
        assert_eq!(sql::tables(&m.sql(&m.statements[1], &|_| None).text), ["orders"]);
    }

    #[test]
    fn fingerprint_ignores_format() {
        let a = parse(X).unwrap();
        let b = parse(&X.replace("from orders o", "\n\n   from   orders o").replace("<!-- ", "<!-- 주석 ")).unwrap();
        let c = parse(&X.replace("a != null", "a == null")).unwrap();
        assert_eq!(a.statements[0].fp, b.statements[0].fp);
        assert_ne!(a.statements[0].fp, c.statements[0].fp);
    }

    #[test]
    fn legacy_ibatis() {
        let m = parse(r#"<sqlMap namespace="order"><select id="list">select * from TB_ORDER where a=#a# order by $col$ desc</select></sqlMap>"#).unwrap();
        assert!(m.legacy);
        let r = m.sql(&m.statements[0], &|_| None);
        assert_eq!(r.substitutions, ["col"]);
        assert_eq!(sql::tables(&r.text), ["TB_ORDER"]);
    }

    #[test]
    fn other_xml_is_ignored_and_broken_is_partial() {
        assert!(parse("<project><mapper/></project>").is_none());
        assert!(parse("<mapper namespace=\"a\"><select id=\"x\">select 1 from a").unwrap().partial);
    }
}
