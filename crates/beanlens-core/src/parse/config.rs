//! `application*.yml`, `application*.properties`를 `키 = 값` 목록으로 편다.

use super::unescape;

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigEntry {
    pub key: String,
    pub value: String,
    pub line: u32,
    pub profile: Option<String>,
}

pub fn profile_of(file_name: &str) -> Option<String> {
    let stem = file_name.rsplit_once('.').map(|x| x.0).unwrap_or(file_name);
    ["application-", "bootstrap-"].iter().find_map(|p| stem.strip_prefix(p)).map(str::to_string)
}

pub fn parse(src: &str, file_name: &str) -> Vec<ConfigEntry> {
    let profile = profile_of(file_name);
    if file_name.ends_with(".properties") { properties(src, profile) } else { yaml(src, profile) }
}

const ON_PROFILE: &[&str] = &["spring.config.activate.on-profile", "spring.profiles"];

fn finish(mut doc: Vec<ConfigEntry>, profile: &Option<String>, out: &mut Vec<ConfigEntry>) {
    let own = doc.iter().find(|e| ON_PROFILE.contains(&e.key.as_str())).map(|e| e.value.clone());
    let p = own.or_else(|| profile.clone());
    for e in &mut doc {
        e.profile = p.clone();
    }
    out.append(&mut doc);
}

fn properties(src: &str, profile: Option<String>) -> Vec<ConfigEntry> {
    let mut out = vec![];
    let mut doc = vec![];
    let mut lines = src.lines().enumerate();
    while let Some((i, raw)) = lines.next() {
        let l = raw.trim_start();
        if l.trim_end() == "#---" || l.trim_end() == "!---" {
            finish(std::mem::take(&mut doc), &profile, &mut out);
            continue;
        }
        if l.is_empty() || l.starts_with(['#', '!']) {
            continue;
        }
        let mut full = l.to_string();
        // 홀수 개의 역슬래시로 끝나면 다음 줄로 이어진다.
        while full.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1 {
            full.pop();
            match lines.next() {
                Some((_, n)) => full.push_str(n.trim_start()),
                None => break,
            }
        }
        let b = full.as_bytes();
        let end = (0..b.len())
            .find(|&j| (matches!(b[j], b'=' | b':') || b[j].is_ascii_whitespace()) && (j == 0 || b[j - 1] != b'\\'))
            .unwrap_or(b.len());
        let rest = full[end..].trim_start();
        let value = rest.strip_prefix(['=', ':']).unwrap_or(rest).trim();
        doc.push(ConfigEntry {
            key: unescape(&full[..end]),
            value: unescape(value),
            line: i as u32 + 1,
            profile: None,
        });
    }
    finish(doc, &profile, &mut out);
    out
}

fn yaml(src: &str, profile: Option<String>) -> Vec<ConfigEntry> {
    let mut out = vec![];
    let mut doc: Vec<ConfigEntry> = vec![];
    // (들여쓰기, 키, 목록 번호)
    let mut stack: Vec<(usize, String)> = vec![];
    let mut lists: Vec<(usize, usize)> = vec![];
    // 여러 줄 값(`|`, `>`)을 읽는 중이면 그 키의 들여쓰기
    let mut block: Option<usize> = None;
    for (i, raw) in src.lines().enumerate() {
        let indent = raw.len() - raw.trim_start_matches(' ').len();
        if let Some(b) = block {
            if raw.trim().is_empty() || indent > b {
                if let Some(e) = doc.last_mut()
                    && !raw.trim().is_empty()
                {
                    if !e.value.is_empty() {
                        e.value.push('\n');
                    }
                    e.value.push_str(raw.trim());
                }
                continue;
            }
            block = None;
        }
        let l = strip_comment(raw);
        if l.trim() == "---" {
            finish(std::mem::take(&mut doc), &profile, &mut out);
            stack.clear();
            lists.clear();
            continue;
        }
        let mut body = l.trim();
        if body.is_empty() || body.starts_with('%') {
            continue;
        }
        let mut at = indent;
        // `- a: 1` 형태: 목록 번호를 키로 쌓는다.
        while let Some(rest) = body.strip_prefix('-').filter(|r| r.is_empty() || r.starts_with(' ')) {
            stack.retain(|(n, k)| *n < at || (*n == at && !k.starts_with('[')));
            lists.retain(|(n, _)| *n <= at);
            let idx = match lists.last_mut() {
                Some((n, c)) if *n == at => {
                    *c += 1;
                    *c
                }
                _ => {
                    lists.push((at, 0));
                    0
                }
            };
            stack.push((at, format!("[{idx}]")));
            let trimmed = rest.trim_start();
            at += 1 + rest.len() - trimmed.len();
            body = trimmed;
        }
        if body.is_empty() {
            continue;
        }
        let in_list = at != indent;
        match split_key(body) {
            Some((k, v)) => {
                if !in_list {
                    lists.retain(|(n, _)| *n < at);
                    stack.retain(|(n, _)| *n < at);
                } else {
                    stack.retain(|(n, _)| *n < at);
                }
                stack.push((at, k.to_string()));
                match v {
                    "" => {}
                    v if v.starts_with(['|', '>']) => {
                        block = Some(at);
                        doc.push(entry(&stack, "", i));
                    }
                    v if v.starts_with('&') && !v.contains(' ') => {}
                    v => doc.push(entry(&stack, v, i)),
                }
            }
            None if in_list => doc.push(entry(&stack, body, i)),
            None => {
                // 이어지는 줄
                if let Some(e) = doc.last_mut() {
                    e.value.push(' ');
                    e.value.push_str(body);
                }
            }
        }
    }
    finish(doc, &profile, &mut out);
    out
}

fn entry(stack: &[(usize, String)], v: &str, i: usize) -> ConfigEntry {
    let mut key = String::new();
    for (_, k) in stack {
        if !key.is_empty() && !k.starts_with('[') {
            key.push('.');
        }
        key.push_str(k);
    }
    ConfigEntry { key, value: unquote(v), line: i as u32 + 1, profile: None }
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        return unescape(&v[1..v.len() - 1]);
    }
    if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        return v[1..v.len() - 1].replace("''", "'");
    }
    v.to_string()
}

fn strip_comment(l: &str) -> &str {
    let b = l.as_bytes();
    let mut q = 0u8;
    for i in 0..b.len() {
        match b[i] {
            c @ (b'"' | b'\'') if q == 0 && (i == 0 || matches!(b[i - 1], b' ' | b':' | b'[' | b',' | b'{')) => q = c,
            c if q != 0 && c == q => q = 0,
            b'#' if q == 0 && (i == 0 || b[i - 1] == b' ' || b[i - 1] == b'\t') => return &l[..i],
            _ => {}
        }
    }
    l
}

fn split_key(s: &str) -> Option<(&str, &str)> {
    if let Some(q) = s.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let end = s[1..].find(q)? + 1;
        let rest = s[end + 1..].trim_start().strip_prefix(':')?;
        return Some((&s[1..end], rest.trim()));
    }
    if s.starts_with(['[', '{']) {
        return None;
    }
    let i = s.find(": ").or_else(|| s.ends_with(':').then(|| s.len() - 1))?;
    Some((s[..i].trim(), s[i + 1..].trim()))
}

const SECRET: &[&str] = &[
    "password",
    "passwd",
    "pwd",
    "secret",
    "token",
    "credential",
    "private",
    "apikey",
    "accesskey",
    "passphrase",
    "salt",
];

/// 화면이나 출력에 값을 그대로 보여주면 안 되는 키인가
pub fn is_secret(key: &str) -> bool {
    let k: String = key.to_ascii_lowercase().chars().filter(|c| !matches!(c, '-' | '_')).collect();
    // `max-token-count` 같은 숫자 설정까지 가리더라도, 새는 것보다 낫다.
    SECRET.iter().any(|s| k.contains(s)) || k.ends_with(".key")
}

/// 보여줘도 되는 값. 비밀 키와 URL 안의 계정 정보를 가린다.
pub fn display_value(key: &str, value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    // `${DB_PASSWORD}`처럼 값이 아니라 참조면 그대로 보여준다.
    let plain_ref = value.starts_with("${") && value.ends_with('}') && !value.contains(':');
    if is_secret(key) && !plain_ref {
        return "••••".into();
    }
    let mut v = value.to_string();
    if let Some(i) = v.find("://")
        && let Some(at) = v[i + 3..].find('@')
        && !v[i + 3..i + 3 + at].contains(['/', '?'])
    {
        v.replace_range(i + 3..i + 3 + at, "••••");
    }
    // `jdbc:…?user=a&password=b`
    if let Some(i) = v.to_ascii_lowercase().find("password=") {
        let s = i + "password=".len();
        let e = v[s..].find(['&', ';']).map(|x| s + x).unwrap_or(v.len());
        v.replace_range(s..e, "••••");
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(e: &[ConfigEntry]) -> Vec<String> {
        e.iter().map(|e| format!("{}={}", e.key, e.value)).collect()
    }

    #[test]
    fn reads_yaml() {
        let y = "# c\nserver:\n  port: 8080 # x\nspring:\n  datasource:\n    url: \"jdbc:h2:mem:a#b\"\napp:\n  hosts:\n    - a\n    - b\n  users:\n  - name: kim\n    age: 3\n  - name: lee\n  text: |\n    line: 1\n    line2\n  last: 'x'\n---\nspring:\n  config:\n    activate:\n      on-profile: prod\nserver.port: 80\n";
        let e = parse(y, "application.yml");
        assert_eq!(
            keys(&e),
            [
                "server.port=8080",
                "spring.datasource.url=jdbc:h2:mem:a#b",
                "app.hosts[0]=a",
                "app.hosts[1]=b",
                "app.users[0].name=kim",
                "app.users[0].age=3",
                "app.users[1].name=lee",
                "app.text=line: 1\nline2",
                "app.last=x",
                "spring.config.activate.on-profile=prod",
                "server.port=80",
            ]
        );
        assert_eq!(e[0].line, 3);
        assert_eq!(e[0].profile, None);
        assert_eq!(e.last().unwrap().profile.as_deref(), Some("prod"));
    }

    #[test]
    fn reads_properties() {
        let e = parse("# x\na.b = 1\nc:2\nlong=a,\\\n   b\nk\\:x=y\n", "application-dev.properties");
        assert_eq!(keys(&e), ["a.b=1", "c=2", "long=a,b", "k:x=y"]);
        assert_eq!(e[0].profile.as_deref(), Some("dev"));
    }

    #[test]
    fn hides_secrets() {
        assert_eq!(display_value("spring.datasource.password", "abc"), "••••");
        assert_eq!(display_value("spring.datasource.password", "${DB_PW}"), "${DB_PW}");
        assert_eq!(display_value("spring.datasource.password", "${DB_PW:abc}"), "••••");
        assert_eq!(display_value("app.api-key", "abc"), "••••");
        assert_eq!(display_value("redis.url", "redis://u:p@host:1/0"), "redis://••••@host:1/0");
        assert_eq!(
            display_value("db.url", "jdbc:mysql://h/db?user=a&password=b&x=1"),
            "jdbc:mysql://h/db?user=a&password=••••&x=1"
        );
        assert_eq!(display_value("server.port", "80"), "80");
    }
}
