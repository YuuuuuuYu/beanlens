//! UTF-8이 아닌 소스 읽기. 오래된 프로젝트에는 MS949(EUC-KR)로 저장한 파일이 남아 있다.

use encoding_rs::{EUC_KR, Encoding};

pub use encoding_rs::UTF_8;

pub type Charset = &'static Encoding;

/// 자바에서 쓰는 이름까지 알아본다: `MS949`, `x-windows-949`, `Cp1252`
pub fn find(name: &str) -> Option<Charset> {
    let n = name.trim().to_lowercase();
    let n = n.strip_prefix("x-").filter(|r| !r.starts_with("mac")).unwrap_or(&n);
    match n {
        "ms949" | "cp949" | "windows-949" | "euc_kr" | "ksc5601" => Some(EUC_KR),
        "cp1252" => Encoding::for_label(b"windows-1252"),
        "ms932" | "windows-31j" | "sjis" => Encoding::for_label(b"shift_jis"),
        "ms936" => Encoding::for_label(b"gbk"),
        "utf8" => Some(UTF_8),
        n => Encoding::for_label(n.as_bytes()),
    }
}

/// 글과 그 인코딩. `declared`는 IDE에 적힌 것이다. 어느 것으로도 온전히 읽히지 않으면 `None`
pub fn decode(b: &[u8], declared: Option<Charset>) -> Option<(String, Charset)> {
    if let Ok(s) = std::str::from_utf8(b) {
        return Some((s.to_string(), UTF_8));
    }
    [declared, Some(EUC_KR)].into_iter().flatten().find_map(|e| {
        let s = e.decode_without_bom_handling_and_without_replacement(b)?.into_owned();
        // 다시 써도 같은 바이트여야 고쳐서 저장할 수 있다.
        (encode(&s, e).as_deref() == Some(b)).then_some((s, e))
    })
}

/// 이 인코딩으로 쓸 수 없는 글자가 있으면 `None`
pub fn encode(s: &str, e: Charset) -> Option<Vec<u8>> {
    let (b, _, bad) = e.encode(s);
    (!bad).then(|| b.into_owned())
}

/// 읽기 전용으로 쓸 글. 한 줄만 깨져 있어도 나머지는 읽는다.
pub fn text(b: Vec<u8>) -> String {
    match String::from_utf8(b) {
        Ok(s) => s,
        Err(e) => {
            let b = e.into_bytes();
            decode(&b, None).map(|x| x.0).unwrap_or_else(|| {
                let line = |l: &[u8]| decode(l, None).map(|x| x.0).unwrap_or_else(|| String::from_utf8_lossy(l).into());
                b.split_inclusive(|c| *c == b'\n').map(line).collect()
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_korean_legacy_files() {
        let b = encode("// 주문 뷁\nint a;\n", EUC_KR).unwrap();
        assert!(std::str::from_utf8(&b).is_err());
        assert_eq!(decode(&b, None), Some(("// 주문 뷁\nint a;\n".into(), EUC_KR)));
        assert_eq!(encode("😀", EUC_KR), None);
        let mixed = [&b[..], "// 한글\n".as_bytes()].concat();
        assert_eq!(text(mixed), "// 주문 뷁\nint a;\n// 한글\n");
        assert_eq!(text(vec![0xff, 0xfe, b'a']).chars().last(), Some('a'));
    }

    #[test]
    fn knows_java_names() {
        for n in ["MS949", "x-windows-949", "EUC-KR", "Cp949", "ks_c_5601-1987"] {
            assert_eq!(find(n), Some(EUC_KR), "{n}");
        }
        assert_eq!(find("UTF-8"), Some(UTF_8));
        assert_eq!(find("ISO-8859-1").map(|e| e.name()), Some("windows-1252"));
        assert_eq!(find("nope"), None);
    }
}
