//! 키 입력을 터미널이 이해하는 바이트로 바꾼다.

use alacritty_terminal::term::TermMode;
use gpui_kit::Keystroke;

/// `None`이면 일반 글자라서 입력기(IME)를 거쳐 들어온다.
pub fn bytes(k: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let m = &k.modifiers;
    if m.platform || m.function {
        return None;
    }
    let code = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
    let plain = code == 1;
    let csi = |end: char| -> Vec<u8> {
        if !plain {
            format!("\x1b[1;{code}{end}").into()
        } else if mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{end}").into()
        } else {
            format!("\x1b[{end}").into()
        }
    };
    let tilde =
        |n: u8| -> Vec<u8> { if plain { format!("\x1b[{n}~").into() } else { format!("\x1b[{n};{code}~").into() } };
    let alt = |b: &[u8]| -> Vec<u8> { if m.alt { [b"\x1b", b].concat() } else { b.to_vec() } };
    Some(match k.key.as_str() {
        // 셸은 그냥 실행, 에이전트 도구는 줄바꿈으로 받아들이는 관례를 따른다.
        "enter" if m.shift || m.alt => b"\x1b\r".to_vec(),
        "enter" => b"\r".to_vec(),
        "tab" if m.shift => b"\x1b[Z".to_vec(),
        "tab" => b"\t".to_vec(),
        "escape" => alt(b"\x1b"),
        "backspace" if m.control => b"\x08".to_vec(),
        "backspace" => alt(b"\x7f"),
        "up" => csi('A'),
        "down" => csi('B'),
        "right" => csi('C'),
        "left" => csi('D'),
        "home" => csi('H'),
        "end" => csi('F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "f1" if plain => b"\x1bOP".to_vec(),
        "f2" if plain => b"\x1bOQ".to_vec(),
        "f3" if plain => b"\x1bOR".to_vec(),
        "f4" if plain => b"\x1bOS".to_vec(),
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        "space" if m.control => vec![0],
        "space" if m.alt => b"\x1b ".to_vec(),
        key if m.control => {
            let c = key.chars().next().filter(|_| key.chars().count() == 1)?;
            let b = match c.to_ascii_lowercase() {
                c @ 'a'..='z' => c as u8 - b'a' + 1,
                '[' => 27,
                '\\' => 28,
                ']' => 29,
                '^' | '6' => 30,
                '_' | '-' | '/' => 31,
                '@' | '2' => 0,
                _ => return None,
            };
            alt(&[b])
        }
        // macOS에서 option은 특수 문자를 넣는 키라 입력기에 맡긴다.
        key if m.alt && !cfg!(target_os = "macos") && key.chars().count() == 1 => {
            let s = if m.shift { key.to_uppercase() } else { key.to_string() };
            alt(s.as_bytes())
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(k: &'static str) -> Option<String> {
        bytes(&Keystroke::parse(k).unwrap(), TermMode::empty()).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn maps_keys() {
        assert_eq!(b("enter").as_deref(), Some("\r"));
        assert_eq!(b("shift-enter").as_deref(), Some("\x1b\r"));
        assert_eq!(b("ctrl-c").as_deref(), Some("\x03"));
        assert_eq!(b("up").as_deref(), Some("\x1b[A"));
        assert_eq!(b("ctrl-right").as_deref(), Some("\x1b[1;5C"));
        assert_eq!(b("shift-tab").as_deref(), Some("\x1b[Z"));
        assert_eq!(b("a"), None);
        assert_eq!(b("shift-a"), None);
        let up = bytes(&Keystroke::parse("up").unwrap(), TermMode::APP_CURSOR);
        assert_eq!(up.as_deref(), Some(&b"\x1bOA"[..]));
    }
}
