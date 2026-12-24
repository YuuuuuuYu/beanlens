//! Kotlin의 `SourceDebugExtension`(SMAP). 인라인 함수의 본문에는 파일 끝을 넘는
//! 가짜 줄 번호가 붙는다. 그 번호를 부른 줄로 되돌린다.

use std::ops::Range;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Smap {
    /// 이 번호까지가 이 파일의 진짜 줄이다
    own: Option<u32>,
    /// 가짜 줄 번호의 범위와, 인라인 함수를 부른 줄
    calls: Vec<(Range<u32>, u32)>,
}

impl Smap {
    pub fn parse(s: &str) -> Self {
        let mut out = Smap::default();
        let (mut stratum, mut in_lines, mut file) = ("", false, 1u32);
        for l in s.lines() {
            match l.split_once(' ').unwrap_or((l, "")) {
                ("*S", n) => (stratum, in_lines, file) = (n.trim(), false, 1),
                ("*L", _) => in_lines = true,
                ("*F" | "*E", _) => in_lines = false,
                _ if in_lines => {
                    // 원본줄[#파일][,반복]:출력줄[,증가]
                    let Some((input, output)) = l.split_once(':') else { continue };
                    let (input, repeat) = input.split_once(',').unwrap_or((input, "1"));
                    let (line, f) = input.split_once('#').unwrap_or((input, ""));
                    file = f.parse().unwrap_or(file);
                    let (at, step) = output.split_once(',').unwrap_or((output, "1"));
                    let n = |s: &str| s.trim().parse::<u32>().ok();
                    let (Some(line), Some(repeat), Some(at), Some(step)) = (n(line), n(repeat), n(at), n(step)) else {
                        continue;
                    };
                    match stratum {
                        // 첫 줄은 `1#1,50:1`처럼 이 파일 자신을 가리킨다.
                        "Kotlin" if file == 1 && line == at && out.own.is_none() => out.own = Some(at + repeat - 1),
                        // 여기서는 출력 쪽 숫자가 범위의 길이다.
                        "KotlinDebug" => {
                            let len = if output.contains(',') { step } else { repeat };
                            out.calls.push((at..at.saturating_add(len.max(1)), line));
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// 인라인 때문에 생긴 줄인가
    pub fn is_inlined(&self, line: u32) -> bool {
        self.own.is_some_and(|n| line > n)
    }

    /// 화면에 보여줄 줄
    pub fn real(&self, line: u32) -> Option<u32> {
        if !self.is_inlined(line) {
            return Some(line);
        }
        self.calls.iter().find(|(r, _)| r.contains(&line)).map(|(_, l)| *l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_inlined_lines_back_to_the_call() {
        let s = "SMAP\nA.kt\nKotlin\n*S Kotlin\n*F\n+ 1 A.kt\ncom/a/A\n+ 2 _Collections.kt\nkotlin/collections/CollectionsKt___CollectionsKt\n*L\n1#1,20:1\n1563#2:21\n1634#2,3:22\n*S KotlinDebug\n*F\n+ 1 A.kt\ncom/a/A\n*L\n9#1:21\n9#1:22,3\n*E\n";
        let m = Smap::parse(s);
        assert_eq!((m.real(9), m.real(20)), (Some(9), Some(20)));
        assert_eq!((m.real(21), m.real(24)), (Some(9), Some(9)));
        assert_eq!(m.real(25), None);
        assert!(m.is_inlined(21) && !m.is_inlined(20));
        assert_eq!(Smap::default().real(999), Some(999));
        Smap::parse("*L\n#,:,\n*S\n*L\n4294967295#1,9:4294967295,9");
    }
}
