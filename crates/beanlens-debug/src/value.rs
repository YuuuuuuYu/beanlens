//! 변수 값을 읽기 쉽게 만든다. 필드만 읽고 메서드는 부르지 않는다.
//! `toString()`이나 `size()`를 부르면 지연 로딩이 일어나 디버깅할 때만 SQL이 나갈 수 있다.

use crate::session::{Vm, soft, split_name};
use crate::wire::{Error, Raw, Result};
use crate::{Note, Value, VarKind, Variable};
use std::rc::Rc;

/// 한 번에 펼치는 칸의 수
const MAX_ITEMS: usize = 200;
/// 화면에 보여줄 문자열의 길이
const MAX_TEXT: usize = 300;
/// 한 줄 요약에 넣을 필드의 수
const PREVIEW: usize = 4;

#[derive(Debug, Clone)]
pub(crate) struct FieldInfo {
    id: u64,
    name: String,
    sig: String,
}

#[derive(Debug, Default)]
pub(crate) struct Fields {
    all: Vec<FieldInfo>,
    /// `java.lang.Enum`을 상속했는가
    is_enum: bool,
}

impl Vm<'_> {
    /// 상속받은 것까지, 정적이 아닌 필드. 자기 클래스의 것이 앞에 온다.
    fn fields_of(&mut self, class: u64) -> Result<Rc<Fields>> {
        if let Some(f) = self.fields.get(&class) {
            return Ok(f.clone());
        }
        let mut out = Fields::default();
        let mut at = class;
        for _ in 0..64 {
            let b = self.ask(2, 4, self.out().class(at))?;
            let mut i = self.input(&b);
            let mut ordinal = false;
            for _ in 0..i.count()? {
                let (id, name, sig, bits) = (i.field()?, i.string()?, i.string()?, i.i32()?);
                const STATIC: i32 = 8;
                if bits & STATIC == 0 {
                    ordinal |= name == "ordinal";
                    out.all.push(FieldInfo { id, name, sig });
                }
            }
            if ordinal && self.signature(at)? == "Ljava/lang/Enum;" {
                out.is_enum = true;
            }
            let b = self.ask(3, 1, self.out().class(at))?;
            at = self.input(&b).class()?;
            if at == 0 {
                break;
            }
        }
        let out = Rc::new(out);
        self.fields.insert(class, out.clone());
        Ok(out)
    }

    fn class_of(&mut self, object: u64) -> Result<(u64, String)> {
        let b = self.ask(9, 1, self.out().object(object))?;
        let mut i = self.input(&b);
        let _ = i.u8()?;
        let id = i.class()?;
        Ok((id, self.signature(id)?))
    }

    fn signature(&mut self, class: u64) -> Result<String> {
        // 배열은 메서드가 없어 `class`로 읽을 수 없다.
        let b = self.ask(2, 1, self.out().class(class))?;
        self.input(&b).string()
    }

    fn read(&mut self, object: u64, fields: &[u64]) -> Result<Vec<Raw>> {
        if fields.is_empty() {
            return Ok(vec![]);
        }
        let mut o = self.out().object(object).i32(fields.len() as i32);
        for f in fields {
            o = o.field(*f);
        }
        let b = self.ask(9, 2, o)?;
        let mut i = self.input(&b);
        (0..i.count()?).map(|_| i.value()).collect()
    }

    /// 이름으로 필드를 읽는다. 없는 필드는 `Null`.
    fn get<const N: usize>(&mut self, object: u64, names: [&str; N]) -> Result<[Raw; N]> {
        let (class, _) = self.class_of(object)?;
        let all = self.fields_of(class)?;
        let ids: Vec<Option<u64>> = names.iter().map(|n| all.all.iter().find(|f| f.name == *n).map(|f| f.id)).collect();
        let known: Vec<u64> = ids.iter().flatten().copied().collect();
        let mut got = self.read(object, &known)?.into_iter();
        let mut out = [Raw::Null; N];
        for (o, id) in out.iter_mut().zip(ids) {
            if id.is_some() {
                *o = got.next().ok_or(Error::Malformed)?;
            }
        }
        Ok(out)
    }

    /// 필드를 차례로 따라간다.
    fn path(&mut self, object: u64, names: &[&str]) -> Result<Option<u64>> {
        let mut at = object;
        for n in names {
            match self.get(at, [n])? {
                [Raw::Object(_, id)] => at = id,
                _ => return Ok(None),
            }
        }
        Ok(Some(at))
    }

    fn string(&mut self, id: u64) -> Result<String> {
        let b = self.ask(10, 1, self.out().object(id))?;
        self.input(&b).string()
    }

    fn array(&mut self, id: u64, from: usize, n: usize) -> Result<Vec<Raw>> {
        let n = n.min(self.array_len(id)?.saturating_sub(from));
        if n == 0 {
            return Ok(vec![]);
        }
        let b = self.ask(13, 2, self.out().object(id).i32(from as i32).i32(n as i32))?;
        let mut i = self.input(&b);
        let tag = i.u8()?;
        let object = matches!(tag, b'L' | b'[' | b's' | b't' | b'g' | b'l' | b'c');
        (0..i.count()?).map(|_| if object { i.value() } else { i.untagged(tag) }).collect()
    }

    fn array_len(&mut self, id: u64) -> Result<usize> {
        let b = self.ask(13, 1, self.out().object(id))?;
        Ok(self.input(&b).i32()?.max(0) as usize)
    }

    /// `declared`는 소스에 적힌 타입. 값이 null일 때만 쓴다.
    pub fn describe(&mut self, v: Raw, declared: &str, depth: usize) -> Result<Value> {
        let ty = pretty_type(declared);
        let plain = |ty: &str, text: String| Value { ty: ty.into(), text, ..Default::default() };
        let id = match v {
            Raw::Bool(b) => return Ok(plain("boolean", b.to_string())),
            Raw::Int(i) => return Ok(plain(if ty.is_empty() { "int" } else { &ty }, i.to_string())),
            Raw::Float(f) => return Ok(plain("float", format!("{f:?}"))),
            Raw::Double(f) => return Ok(plain("double", format!("{f:?}"))),
            Raw::Char(c) => {
                let c = char::from_u32(c as u32).unwrap_or(char::REPLACEMENT_CHARACTER);
                return Ok(plain("char", format!("{c:?}")));
            }
            Raw::Void => return Ok(plain("void", String::new())),
            Raw::Null => return Ok(plain(&ty, "null".into())),
            Raw::Object(..) => v.object().unwrap_or_default(),
        };
        match self.describe_object(v, id, depth) {
            // 답이 이상한 값 하나 때문에 나머지 변수를 못 보게 하지 않는다.
            Err(e) if !e.is_fatal() => Ok(Value { ty, text: "?".into(), object: Some(id), ..Default::default() }),
            r => r,
        }
    }

    fn describe_object(&mut self, v: Raw, id: u64, depth: usize) -> Result<Value> {
        if let Raw::Object(b's', _) = v {
            let text = match self.string(id) {
                Ok(s) => quote(&s),
                Err(Error::TooLarge) => "\"…\"".into(),
                Err(e) => return Err(e),
            };
            return Ok(Value { ty: "String".into(), text, ..Default::default() });
        }
        let (class, sig) = self.class_of(id)?;
        if sig.starts_with('[') {
            return Ok(Value {
                ty: pretty_type(&sig),
                len: Some(self.array_len(id)?),
                object: Some(id),
                ..Default::default()
            });
        }
        let (package, name) = split_name(&sig);
        let mut out = Value { ty: pretty_type(&sig), object: Some(id), ..Default::default() };
        let full = format!("{package}.{name}");

        if let Some(text) = self.scalar(id, &full)? {
            return Ok(Value { ty: out.ty, text, ..Default::default() });
        }
        let fields = self.fields_of(class)?;
        if fields.is_enum
            && let [Raw::Object(_, n)] = self.get(id, ["name"])?
        {
            out.text = self.string(n)?;
            // 상수마다 따로 만들어진 클래스(`Status$1`)는 원래 이름으로 보여준다.
            out.ty = out.ty.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('$').to_string();
            return Ok(out);
        }
        if name.contains("HibernateProxy") {
            out.note = Some(Note::Proxy);
            if let Some(i) = self.path(id, &["$$_hibernate_interceptor"])?
                && let [done] = self.get(i, ["initialized"])?
                && done.int() != Some(1)
            {
                out.note = Some(Note::NotLoaded);
            }
            return Ok(out);
        }
        if name.contains("$$") || name.starts_with("$Proxy") {
            out.note = Some(Note::Proxy);
            return Ok(out);
        }
        if full.starts_with("org.hibernate.collection.") {
            if let [done] = self.get(id, ["initialized"])?
                && done.int() != Some(1)
            {
                out.note = Some(Note::NotLoaded);
                return Ok(out);
            }
            if let Some(inner) = self.hibernate_inner(id)? {
                out.len = self.size(inner)?;
            }
            return Ok(out);
        }
        out.len = self.size(id)?;
        if out.len.is_none() && depth == 0 && self.is_own(&package) {
            out.text = self.preview(id, &fields.all)?;
        }
        Ok(out)
    }

    /// 주문 한 건을 펼치지 않고도 알아볼 수 있게 간단한 필드 몇 개를 보여준다.
    fn preview(&mut self, id: u64, fields: &[FieldInfo]) -> Result<String> {
        let simple = |f: &&FieldInfo| {
            let s = f.sig.as_str();
            s.len() == 1 || s == "Ljava/lang/String;" || s.starts_with("Ljava/lang/") || s.starts_with("Ljava/math/")
        };
        let picked: Vec<_> =
            fields.iter().filter(simple).filter(|f| !is_hidden(&f.name)).take(PREVIEW).cloned().collect();
        let values = self.read(id, &picked.iter().map(|f| f.id).collect::<Vec<_>>())?;
        let mut parts = vec![];
        for (f, v) in picked.iter().zip(values) {
            let d = self.describe(v, &f.sig, 1)?;
            if !d.text.is_empty() {
                parts.push(format!("{}={}", f.name, d.text.chars().take(40).collect::<String>()));
            }
        }
        Ok(parts.join(", "))
    }

    /// 한 값으로 나타낼 수 있는 JDK 타입
    fn scalar(&mut self, id: u64, class: &str) -> Result<Option<String>> {
        Ok(Some(match class {
            "java.lang.Integer"
            | "java.lang.Long"
            | "java.lang.Short"
            | "java.lang.Byte"
            | "java.lang.Boolean"
            | "java.lang.Character"
            | "java.lang.Double"
            | "java.lang.Float" => {
                let [v] = self.get(id, ["value"])?;
                self.describe(v, "", 1)?.text
            }
            "java.util.concurrent.atomic.AtomicInteger" | "java.util.concurrent.atomic.AtomicLong" => {
                let [v] = self.get(id, ["value"])?;
                self.describe(v, "", 1)?.text
            }
            "java.util.concurrent.atomic.AtomicBoolean" => {
                let [v] = self.get(id, ["value"])?;
                (v.int() == Some(1)).to_string()
            }
            "java.math.BigInteger" => decimal(&self.big(id)?, 0),
            "java.math.BigDecimal" => {
                let [compact, scale, big] = self.get(id, ["intCompact", "scale", "intVal"])?;
                let digits = match (compact.int(), big) {
                    (Some(c), _) if c != i64::MIN => c.to_string(),
                    (_, Raw::Object(_, b)) => self.big(b)?,
                    _ => return Ok(None),
                };
                decimal(&digits, scale.int().unwrap_or(0))
            }
            "java.util.UUID" => {
                let [a, b] = self.get(id, ["mostSigBits", "leastSigBits"])?;
                let h = format!("{:016x}{:016x}", a.int().unwrap_or(0), b.int().unwrap_or(0));
                format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
            }
            "java.time.LocalDate" => self.date(id)?,
            "java.time.LocalTime" => self.time(id)?,
            "java.time.LocalDateTime" => self.date_time(id)?,
            "java.time.OffsetDateTime" | "java.time.ZonedDateTime" => {
                let [t, o, z] = self.get(id, ["dateTime", "offset", "zone"])?;
                let (Some(t), Some(o)) = (t.object(), o.object()) else { return Ok(None) };
                let [secs] = self.get(o, ["totalSeconds"])?;
                let zone = match z {
                    Raw::Object(_, z) => match self.get(z, ["id"])? {
                        [Raw::Object(b's', s)] => format!("[{}]", self.string(s)?),
                        _ => String::new(),
                    },
                    _ => String::new(),
                };
                format!("{}{}{zone}", self.date_time(t)?, offset(secs.int().unwrap_or(0)))
            }
            "java.time.Instant" => {
                let [s, n] = self.get(id, ["seconds", "nanos"])?;
                format!("{}Z", epoch(s.int().unwrap_or(0), n.int().unwrap_or(0)))
            }
            "java.util.Date" | "java.sql.Timestamp" | "java.sql.Date" => {
                let [ms] = self.get(id, ["fastTime"])?;
                let ms = ms.int().unwrap_or(0);
                format!("{}Z", epoch(ms.div_euclid(1000), ms.rem_euclid(1000) * 1_000_000))
            }
            "java.time.Duration" => {
                let [s, n] = self.get(id, ["seconds", "nanos"])?;
                format!(
                    "{}s",
                    decimal(&format!("{}{:09}", s.int().unwrap_or(0), n.int().unwrap_or(0)), 9)
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                )
            }
            _ => return Ok(None),
        }))
    }

    /// `BigInteger`의 크기 배열을 십진수로 바꾼다.
    fn big(&mut self, id: u64) -> Result<String> {
        let [sign, mag] = self.get(id, ["signum", "mag"])?;
        let Some(mag) = mag.object() else { return Ok("0".into()) };
        let words: Vec<u32> = self.array(mag, 0, 64)?.into_iter().filter_map(Raw::int).map(|v| v as u32).collect();
        let s = to_decimal(&words);
        Ok(if sign.int() == Some(-1) { format!("-{s}") } else { s })
    }

    fn date(&mut self, id: u64) -> Result<String> {
        let [y, m, d] = self.get(id, ["year", "month", "day"])?.map(|v| v.int().unwrap_or(0));
        Ok(format!("{y:04}-{m:02}-{d:02}"))
    }

    fn time(&mut self, id: u64) -> Result<String> {
        let [h, m, s, n] = self.get(id, ["hour", "minute", "second", "nano"])?.map(|v| v.int().unwrap_or(0));
        Ok(clock(h, m, s, n))
    }

    fn date_time(&mut self, id: u64) -> Result<String> {
        let [d, t] = self.get(id, ["date", "time"])?;
        match (d.object(), t.object()) {
            (Some(d), Some(t)) => Ok(format!("{}T{}", self.date(d)?, self.time(t)?)),
            _ => Err(Error::Malformed),
        }
    }

    // ── 목록과 맵 ───────────────────────────────────────────

    fn hibernate_inner(&mut self, id: u64) -> Result<Option<u64>> {
        Ok(self.get(id, ["bag", "list", "set", "map"])?.into_iter().find_map(Raw::object))
    }

    fn size(&mut self, id: u64) -> Result<Option<usize>> {
        let (_, sig) = self.class_of(id)?;
        if sig.starts_with('[') {
            return self.array_len(id).map(Some);
        }
        let known = |v: Raw| v.int().map(|n| n.max(0) as usize);
        Ok(match sig.trim_start_matches("Ljava/util/").trim_end_matches(';') {
            "ArrayList"
            | "LinkedList"
            | "HashMap"
            | "LinkedHashMap"
            | "TreeMap"
            | "ImmutableCollections$MapN"
            | "ImmutableCollections$SetN"
            | "ArrayDeque"
            | "PriorityQueue"
            | "IdentityHashMap" => {
                let [s] = self.get(id, ["size"])?;
                known(s)
            }
            "Vector" | "Stack" => known(self.get(id, ["elementCount"])?[0]),
            "HashSet" | "LinkedHashSet" => match self.path(id, &["map"])? {
                Some(m) => known(self.get(m, ["size"])?[0]),
                None => None,
            },
            "TreeSet" => match self.path(id, &["m"])? {
                Some(m) => known(self.get(m, ["size"])?[0]),
                None => None,
            },
            "concurrent/ConcurrentHashMap" => known(self.get(id, ["baseCount"])?[0]),
            "Arrays$ArrayList" => match self.path(id, &["a"])? {
                Some(a) => Some(self.array_len(a)?),
                None => None,
            },
            "ImmutableCollections$ListN" => match self.path(id, &["elements"])? {
                Some(a) => Some(self.array_len(a)?),
                None => None,
            },
            "ImmutableCollections$List12" | "ImmutableCollections$Set12" => Some(self.pair(id)?.len()),
            "ImmutableCollections$Map1"
            | "Collections$SingletonList"
            | "Collections$SingletonSet"
            | "Collections$SingletonMap" => Some(1),
            "Collections$EmptyList" | "Collections$EmptyMap" | "Collections$EmptySet" => Some(0),
            s if s.starts_with("Collections$Unmodifiable") || s.starts_with("Collections$Synchronized") => {
                match self.get(id, ["m", "c"])?.into_iter().find_map(Raw::object) {
                    Some(inner) => self.size(inner)?,
                    None => None,
                }
            }
            _ => None,
        })
    }

    /// `List.of(a)`와 `List.of(a, b)`는 같은 클래스다. 하나일 때는 둘째 칸에 빈 표시가 들어 있다.
    fn pair(&mut self, id: u64) -> Result<Vec<Raw>> {
        let [a, b] = self.get(id, ["e0", "e1"])?;
        let empty = match b {
            Raw::Null => true,
            // JDK 11부터는 빈 표시로 `new Object()`를 쓴다.
            Raw::Object(_, o) => self.class_of(o)?.1 == "Ljava/lang/Object;",
            _ => false,
        };
        Ok(if empty { vec![a] } else { vec![a, b] })
    }

    /// 목록이면 칸들. 목록이 아니면 `None`.
    fn items(&mut self, id: u64, sig: &str) -> Result<Option<Vec<Raw>>> {
        if sig.starts_with('[') {
            return self.array(id, 0, MAX_ITEMS).map(Some);
        }
        let v = match sig.trim_start_matches("Ljava/util/").trim_end_matches(';') {
            "ArrayList" | "Vector" | "Stack" => {
                let n = self.size(id)?.unwrap_or(0).min(MAX_ITEMS);
                match self.path(id, &["elementData"])? {
                    Some(a) => self.array(a, 0, n)?,
                    None => vec![],
                }
            }
            "LinkedList" => {
                let mut v = vec![];
                let mut at = self.path(id, &["first"])?;
                while let Some(n) = at.filter(|_| v.len() < MAX_ITEMS) {
                    let [item, next] = self.get(n, ["item", "next"])?;
                    v.push(item);
                    at = next.object();
                }
                v
            }
            "Arrays$ArrayList" => match self.path(id, &["a"])? {
                Some(a) => self.array(a, 0, MAX_ITEMS)?,
                None => vec![],
            },
            "ImmutableCollections$ListN" | "ImmutableCollections$SetN" => match self.path(id, &["elements"])? {
                Some(a) => {
                    let mut v = self.array(a, 0, MAX_ITEMS * 2)?;
                    v.retain(|x| *x != Raw::Null || sig.contains("ListN"));
                    v
                }
                None => vec![],
            },
            "ImmutableCollections$List12" | "ImmutableCollections$Set12" => self.pair(id)?,
            "Collections$SingletonList" | "Collections$SingletonSet" => self.get(id, ["element"])?.to_vec(),
            "Collections$EmptyList" | "Collections$EmptySet" => vec![],
            "HashSet" | "LinkedHashSet" => match self.path(id, &["map"])? {
                Some(m) => self.entries(m)?.unwrap_or_default().into_iter().map(|e| e.0).collect(),
                None => vec![],
            },
            "TreeSet" => match self.path(id, &["m"])? {
                Some(m) => self.entries(m)?.unwrap_or_default().into_iter().map(|e| e.0).collect(),
                None => vec![],
            },
            _ => return Ok(None),
        };
        Ok(Some(v))
    }

    fn entries(&mut self, id: u64) -> Result<Option<Vec<(Raw, Raw)>>> {
        let (_, sig) = self.class_of(id)?;
        let mut v = vec![];
        match sig.trim_start_matches("Ljava/util/").trim_end_matches(';') {
            "LinkedHashMap" => {
                let mut at = self.path(id, &["head"])?;
                while let Some(n) = at.filter(|_| v.len() < MAX_ITEMS) {
                    let [k, x, next] = self.get(n, ["key", "value", "after"])?;
                    v.push((k, x));
                    at = next.object();
                }
            }
            "HashMap" | "concurrent/ConcurrentHashMap" => {
                let value = if sig.contains("Concurrent") { "val" } else { "value" };
                let Some(table) = self.path(id, &["table"])? else { return Ok(Some(v)) };
                let len = self.array_len(table)?;
                let mut from = 0;
                while from < len && v.len() < MAX_ITEMS {
                    for slot in self.array(table, from, 256)? {
                        let mut at = slot.object();
                        while let Some(n) = at.filter(|_| v.len() < MAX_ITEMS) {
                            let [k, x, next] = self.get(n, ["key", value, "next"])?;
                            if k != Raw::Null || value == "value" {
                                v.push((k, x));
                            }
                            at = next.object();
                        }
                    }
                    from += 256;
                }
            }
            "TreeMap" => {
                let mut stack = vec![];
                let mut at = self.path(id, &["root"])?;
                while v.len() < MAX_ITEMS && stack.len() < 128 {
                    while let Some(n) = at {
                        stack.push(n);
                        at = self.get(n, ["left"])?[0].object();
                        if stack.len() >= 128 {
                            break;
                        }
                    }
                    let Some(n) = stack.pop() else { break };
                    let [k, x, right] = self.get(n, ["key", "value", "right"])?;
                    v.push((k, x));
                    at = right.object();
                }
            }
            "ImmutableCollections$Map1" => {
                let [k, x] = self.get(id, ["k0", "v0"])?;
                v.push((k, x));
            }
            "Collections$SingletonMap" => {
                let [k, x] = self.get(id, ["k", "v"])?;
                v.push((k, x));
            }
            "Collections$EmptyMap" => {}
            "ImmutableCollections$MapN" => {
                if let Some(a) = self.path(id, &["table"])? {
                    let all = self.array(a, 0, MAX_ITEMS * 4)?;
                    v.extend(all.chunks(2).filter(|c| c.len() == 2 && c[0] != Raw::Null).map(|c| (c[0], c[1])));
                }
            }
            _ => return Ok(None),
        }
        Ok(Some(v))
    }

    pub fn children(&mut self, id: u64) -> Result<Vec<Variable>> {
        let (class, sig) = self.class_of(id)?;
        let (package, name) = split_name(&sig);
        // 감싼 객체는 원래 객체를 바로 보여준다.
        let inner = if name.contains("$$SpringCGLIB$$") || name.contains("$$EnhancerBySpringCGLIB$$") {
            self.path(id, &["CGLIB$CALLBACK_0", "advised", "targetSource", "target"]).or_else(soft)?
        } else if name.starts_with("$Proxy") {
            self.path(id, &["h", "advised", "targetSource", "target"]).or_else(soft)?
        } else if name.contains("HibernateProxy") {
            self.path(id, &["$$_hibernate_interceptor", "target"]).or_else(soft)?
        } else if package.starts_with("org.hibernate.collection") {
            self.hibernate_inner(id)?
        } else if name.starts_with("Collections$Unmodifiable") || name.starts_with("Collections$Synchronized") {
            self.get(id, ["m", "c"])?.into_iter().find_map(Raw::object)
        } else {
            None
        };
        if let Some(i) = inner {
            return self.children(i);
        }
        if let Some(items) = self.items(id, &sig)? {
            let sig = sig.strip_prefix('[').unwrap_or("").to_string();
            let mut out = vec![];
            for (n, v) in items.into_iter().enumerate().take(MAX_ITEMS) {
                let value = self.describe(v, &sig, 0)?;
                out.push(Variable { name: n.to_string(), kind: VarKind::Item, value });
            }
            return Ok(out);
        }
        if let Some(entries) = self.entries(id)? {
            let mut out = vec![];
            for (k, v) in entries {
                let k = self.describe(k, "", 1)?;
                let name = if k.text.is_empty() { k.ty } else { k.text };
                out.push(Variable { name, kind: VarKind::Item, value: self.describe(v, "", 0)? });
            }
            return Ok(out);
        }
        let fields: Vec<_> =
            self.fields_of(class)?.all.iter().filter(|f| !is_hidden(&f.name)).take(500).cloned().collect();
        let values = self.read(id, &fields.iter().map(|f| f.id).collect::<Vec<_>>())?;
        let mut out = vec![];
        for (f, v) in fields.into_iter().zip(values) {
            out.push(Variable { value: self.describe(v, &f.sig, 0)?, name: f.name, kind: VarKind::Field });
        }
        Ok(out)
    }
}

/// 라이브러리가 바이트코드에 끼워 넣은 필드
fn is_hidden(n: &str) -> bool {
    n.starts_with("$$_hibernate") || n.starts_with("CGLIB$") || n.starts_with("$jacoco") || n.starts_with("__$")
}

/// `[Lcom/shop/Order$Item;` → `Item[]`
fn pretty_type(sig: &str) -> String {
    let base = sig.trim_start_matches('[');
    let dims = "[]".repeat(sig.len() - base.len());
    let name = match base {
        "Z" => "boolean".to_string(),
        "B" => "byte".into(),
        "S" => "short".into(),
        "I" => "int".into(),
        "J" => "long".into(),
        "C" => "char".into(),
        "F" => "float".into(),
        "D" => "double".into(),
        _ => {
            let (_, n) = split_name(base);
            // 프록시 이름은 원래 이름만 남긴다.
            let n = n.split("$$").next().filter(|s| !s.is_empty()).unwrap_or(&n).to_string();
            let n = n.split("$HibernateProxy").next().unwrap_or(&n).to_string();
            match n.rsplit_once('$') {
                // 이름 없는 클래스는 바깥 이름까지 보여준다.
                Some((_, last)) if !last.is_empty() && !last.starts_with(|c: char| c.is_ascii_digit()) => last.into(),
                _ => n,
            }
        }
    };
    name + &dims
}

fn quote(s: &str) -> String {
    let mut t: String = s.chars().take(MAX_TEXT).collect();
    if t.len() < s.len() {
        t.push('…');
    }
    format!(
        "\"{}\"",
        t.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t").replace('"', "\\\"")
    )
}

/// 소수점을 넣는다. (`12345`, 2) → `123.45`
fn decimal(digits: &str, scale: i64) -> String {
    let (sign, d) = digits.strip_prefix('-').map(|d| ("-", d)).unwrap_or(("", digits));
    match scale {
        0 => digits.to_string(),
        1..=400 => {
            let s = scale as usize;
            let d = if d.len() <= s { format!("{}{d}", "0".repeat(s + 1 - d.len())) } else { d.to_string() };
            format!("{sign}{}.{}", &d[..d.len() - s], &d[d.len() - s..])
        }
        _ => format!("{digits}E{}", -scale),
    }
}

fn to_decimal(words: &[u32]) -> String {
    let mut w = words.to_vec();
    let mut parts = vec![];
    while w.iter().any(|x| *x != 0) {
        let mut rem = 0u64;
        for x in &mut w {
            let v = rem << 32 | *x as u64;
            (*x, rem) = ((v / 1_000_000_000) as u32, v % 1_000_000_000);
        }
        parts.push(rem);
    }
    match parts.split_last() {
        None => "0".into(),
        Some((top, rest)) => rest.iter().rev().fold(top.to_string(), |a, p| format!("{a}{p:09}")),
    }
}

fn clock(h: i64, m: i64, s: i64, nano: i64) -> String {
    let base = format!("{h:02}:{m:02}:{s:02}");
    if nano == 0 { base } else { format!("{base}.{}", format!("{nano:09}").trim_end_matches('0')) }
}

fn offset(secs: i64) -> String {
    if secs == 0 {
        return "Z".into();
    }
    let a = secs.abs();
    format!("{}{:02}:{:02}", if secs < 0 { '-' } else { '+' }, a / 3600, a / 60 % 60)
}

/// 1970년부터의 초를 날짜와 시각으로 (그레고리력)
fn epoch(secs: i64, nano: i64) -> String {
    let (days, t) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{}", clock(t / 3600, t / 60 % 60, t % 60, nano))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_values() {
        assert_eq!(decimal("12345", 2), "123.45");
        assert_eq!(decimal("-5", 2), "-0.05");
        assert_eq!(decimal("1", -3), "1E3");
        assert_eq!(to_decimal(&[1, 0]), "4294967296");
        assert_eq!(
            to_decimal(&[0x204fce5e, 0x3e250261]),
            "2328306436538696289".replace("2328306436538696289", &(0x204fce5e3e250261u64.to_string()))
        );
        assert_eq!(to_decimal(&[]), "0");
        assert_eq!(epoch(0, 0), "1970-01-01T00:00:00");
        assert_eq!(epoch(1_735_689_599, 500_000_000), "2024-12-31T23:59:59.5");
        assert_eq!(epoch(-1, 0), "1969-12-31T23:59:59");
        assert_eq!((offset(32400), offset(-12600)), ("+09:00".into(), "-03:30".into()));
        assert_eq!(quote("a\"\n"), "\"a\\\"\\n\"");
    }

    #[test]
    fn names_types() {
        assert_eq!(pretty_type("[[Lcom/shop/Order$Item;"), "Item[][]");
        assert_eq!(pretty_type("Lcom/shop/OrderService$$SpringCGLIB$$0;"), "OrderService");
        assert_eq!(pretty_type("Lcom/shop/Order$1;"), "Order$1");
        assert_eq!(pretty_type("Lcom/shop/Order$HibernateProxy$a1;"), "Order");
        assert_eq!(pretty_type("J"), "long");
    }
}
