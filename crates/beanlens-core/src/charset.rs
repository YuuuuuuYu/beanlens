//! UTF-8이 아닌 글 읽기. 오래된 프로젝트에는 MS949(EUC-KR)로 저장한 소스가 있고, 로그도 그렇게 나온다.

use encoding_rs::{EUC_KR, Encoding};
use std::borrow::Cow;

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
        "ms950" | "windows-950" => Encoding::for_label(b"big5"),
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

/// 프로그램이 내보내는 바이트를 UTF-8로 바꾼다. 글자 중간에서 잘려 들어와도 된다.
///
/// UTF-8로 읽히는 곳은 UTF-8로, 아닌 곳만 다른 인코딩으로 읽는다. 한 터미널에 빌드 도구는 UTF-8로,
/// 애플리케이션은 EUC-KR로 쓰는 일이 흔하다.
pub struct Stream {
    /// 없으면 UTF-8뿐이다
    other: Option<Charset>,
    /// UTF-8이 아닌 글이 나온 적이 있다
    mixed: bool,
    /// 아직 다 들어오지 않은 글자
    rest: Vec<u8>,
}

impl Stream {
    /// `chosen`은 사용자가 고른 것, `project`는 프로젝트의 것
    pub fn new(chosen: Option<Charset>, project: Option<Charset>) -> Self {
        let other = chosen.or(project.filter(|e| *e != UTF_8)).unwrap_or(EUC_KR);
        Self { other: Some(other).filter(|e| *e != UTF_8), mixed: chosen.is_some(), rest: vec![] }
    }

    pub fn read<'a>(&mut self, b: &'a [u8]) -> Cow<'a, [u8]> {
        let Some(other) = self.other else { return Cow::Borrowed(b) };
        if self.rest.is_empty() && b.is_ascii() {
            return Cow::Borrowed(b);
        }
        let mut all = std::mem::take(&mut self.rest);
        all.extend_from_slice(b);
        self.mixed |= std::str::from_utf8(&all).is_err_and(|e| e.error_len().is_some());
        let mut out = String::with_capacity(all.len());
        let mut at = 0;
        while at < all.len() {
            let end = |from: usize, ascii: bool| {
                all[from..].iter().position(|c| c.is_ascii() != ascii).map_or(all.len(), |n| from + n)
            };
            let plain = end(at, true);
            out.push_str(std::str::from_utf8(&all[at..plain]).unwrap_or_default());
            at = plain;
            // 아스키가 아닌 글자들을 한 덩어리로 보고 정한다.
            let run = &all[at..end(at, false)];
            let last = at + run.len() == all.len();
            match std::str::from_utf8(run) {
                // 두 바이트짜리로만 된 것(`Ȯ`)은 EUC-KR의 한글(`확`)과 모양이 같다.
                Ok(s) if !self.mixed || s.chars().any(|c| c.len_utf8() > 2) => {
                    out.push_str(s);
                    at += run.len();
                }
                // 세 바이트 넘는 글자의 앞부분이면 나머지를 기다린다. EUC-KR이라면 드문 한자다.
                Err(e) if last && e.error_len().is_none() && (!self.mixed || run[e.valid_up_to()] >= 0xe0) => {
                    out.push_str(std::str::from_utf8(&run[..e.valid_up_to()]).unwrap_or_default());
                    self.rest = run[e.valid_up_to()..].to_vec();
                    return Cow::Owned(out.into_bytes());
                }
                _ => {
                    let stop = at + run.len();
                    while at < stop {
                        // 한 바이트로 된 글자가 먼저다. 뒤 바이트는 아스키일 수도 있다.
                        let read = |n: usize| {
                            let c = all.get(at..at + n)?;
                            Some((other.decode_without_bom_handling_and_without_replacement(c)?, n))
                        };
                        match read(1).or_else(|| read(2)) {
                            Some((s, n)) => {
                                out.push_str(&s);
                                at += n;
                            }
                            None if at + 1 == all.len() => {
                                self.rest = all[at..].to_vec();
                                return Cow::Owned(out.into_bytes());
                            }
                            None => {
                                out.push('\u{fffd}');
                                at += 1;
                            }
                        }
                    }
                }
            }
        }
        Cow::Owned(out.into_bytes())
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

    /// `size` 바이트씩 끊어서 읽는다.
    fn read(s: &mut Stream, b: &[u8], size: usize) -> String {
        let all: Vec<u8> = b.chunks(size).flat_map(|c| s.read(c).into_owned()).collect();
        String::from_utf8_lossy(&all).into_owned()
    }

    #[test]
    fn a_stream_reads_what_it_is_told() {
        let sjis = find("Shift_JIS");
        let text = "\x1b[31m注文 ｱ表\x1b[0m\r\n";
        for size in [1, 3, 100] {
            assert_eq!(read(&mut Stream::new(sjis, None), &encode(text, sjis.unwrap()).unwrap(), size), text);
        }
        // 고른 것과 다른 UTF-8이 섞여 있어도 읽는다.
        let kr = Some(EUC_KR);
        let mixed = [encode("확 트\n", EUC_KR).unwrap(), "주문 확인\n".into()].concat();
        assert_eq!(read(&mut Stream::new(kr, None), &mixed, 1), "확 트\n주문 확인\n");
        // UTF-8을 고르면 짐작하지 않는다.
        let b = encode("주문", EUC_KR).unwrap();
        assert_eq!(&*Stream::new(Some(UTF_8), kr).read(&b), &b[..]);
    }

    #[test]
    fn a_stream_tells_utf8_from_the_rest() {
        let kr = |s: &str| encode(s, EUC_KR).unwrap();
        let auto = || Stream::new(None, None);
        let mixed = [&kr("INFO 결제 체크 확 트 뷁a 똠방\n")[..], "> 빌드 성공\n".as_bytes(), &kr("끝\n")].concat();
        assert_eq!(read(&mut auto(), &mixed, 1000), "INFO 결제 체크 확 트 뷁a 똠방\n> 빌드 성공\n끝\n");
        // UTF-8뿐이면 어떻게 잘려도 그대로다.
        let text = "é 주문 😀 확인\n";
        for size in 1..6 {
            assert_eq!(read(&mut auto(), text.as_bytes(), size), text, "{size}");
        }
        // 한 번 EUC-KR을 본 다음에는 잘려 들어와도 읽는다.
        let mut s = auto();
        s.read(&kr("주문\n"));
        assert_eq!(read(&mut s, &kr("확인 처리 카트\n"), 1), "확인 처리 카트\n");
        assert_eq!(read(&mut s, "빌드 성공\n".as_bytes(), 1), "빌드 성공\n");
        // 프로젝트의 인코딩이 다르면 그것으로 읽는다.
        let sjis = find("ms932");
        assert_eq!(read(&mut Stream::new(None, sjis), &encode("注文\n", sjis.unwrap()).unwrap(), 100), "注文\n");
        assert_eq!(read(&mut auto(), b"\xff\xffok\n", 100), "\u{fffd}\u{fffd}ok\n");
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
