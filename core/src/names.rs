//! 파일 이름 — 옛 윈도(CP949)와 맥(풀어진 자모) 이름을 바로잡고, 위험한 이름을 막는다.

use encoding_rs::{Encoding, BIG5, EUC_KR, GBK, SHIFT_JIS};
use std::borrow::Cow;
use unicode_normalization::{is_nfc, UnicodeNormalization};
use windows_sys::Win32::Globalization::GetACP;

pub fn nfc(s: &str) -> String {
    if is_nfc(s) {
        s.to_owned()
    } else {
        s.nfc().collect()
    }
}

/// UTF-8 표시가 없는 이름을 어떻게 읽을지. 한 압축 안의 이름은 모두 같은 방식으로 읽는다.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Charset {
    Utf8,
    Legacy(&'static Encoding),
    /// 어느 것도 맞지 않으면 바이트를 그대로 글자로 본다.
    Raw,
}

impl Charset {
    /// 이름들을 모두 읽어 낼 수 있는 첫 방식을 고른다.
    pub fn detect<'a>(names: impl Iterator<Item = &'a [u8]> + Clone) -> Charset {
        Self::detect_for(names, unsafe { GetACP() })
    }

    fn detect_for<'a>(names: impl Iterator<Item = &'a [u8]> + Clone, acp: u32) -> Charset {
        // 맥은 UTF-8 로 적고도 표시를 하지 않는다. 옛 한글 이름이 우연히 UTF-8 이 되는 일은 드물다.
        if names.clone().all(|n| std::str::from_utf8(n).is_ok()) {
            return Charset::Utf8;
        }
        let local = match acp {
            932 => SHIFT_JIS,
            936 => GBK,
            950 => BIG5,
            _ => EUC_KR,
        };
        let order = [local, EUC_KR, SHIFT_JIS, GBK, BIG5];
        for enc in order {
            if names.clone().all(|n| enc.decode_without_bom_handling_and_without_replacement(n).is_some()) {
                return Charset::Legacy(enc);
            }
        }
        Charset::Raw
    }

    pub fn decode<'a>(&self, raw: &'a [u8]) -> Cow<'a, str> {
        match self {
            Charset::Utf8 => String::from_utf8_lossy(raw),
            Charset::Legacy(enc) => enc.decode_without_bom_handling(raw).0,
            Charset::Raw => raw.iter().map(|&b| b as char).collect::<String>().into(),
        }
    }
}

/// 압축 안의 이름을 윈도에 만들 수 있는 이름으로 바꾼다. 바깥으로 나가려는 이름은 `None`.
pub fn safe_path(name: &str) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => return None,
            _ => out.push(safe_part(part)),
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out.join("\\"))
    }
}

fn safe_part(part: &str) -> String {
    let mut s: String = part
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            c if (c as u32) < 32 => '_',
            // 글자 차례를 뒤집어 확장자를 속이는 표시.
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '_',
            c => c,
        })
        .collect();
    while s.ends_with(['.', ' ']) {
        s.pop();
        s.push('_');
    }
    let stem = s.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.chars().count() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.chars().last().is_some_and(|c| c.is_ascii_digit() || "¹²³".contains(c)));
    if reserved {
        s.insert(0, '_');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_jamo_is_composed() {
        assert_eq!(nfc("\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}.txt"), "한글.txt");
    }

    #[test]
    fn old_korean_names() {
        let raw: Vec<&[u8]> = vec![b"a.txt", b"\xC7\xD1\xB1\xDB.txt"];
        let c = Charset::detect_for(raw.iter().copied(), 949);
        assert_eq!(c.decode(raw[1]), "한글.txt");
        // 똠방각하 — 완성형 2350자 밖의 글자도 읽는다.
        let (bytes, _, bad) = EUC_KR.encode("똠방각하 펲시콜라.hwp");
        assert!(!bad);
        let c = Charset::detect_for([&bytes[..]].into_iter(), 949);
        assert_eq!(c.decode(&bytes), "똠방각하 펲시콜라.hwp");
    }

    #[test]
    fn unmarked_utf8() {
        let raw = "원고/125화.hwp".as_bytes();
        assert_eq!(Charset::detect_for([raw].into_iter(), 949), Charset::Utf8);
    }

    #[test]
    fn dangerous_names() {
        assert_eq!(safe_path("../../a.txt"), None);
        assert_eq!(safe_path("a/..\\..\\b"), None);
        assert_eq!(safe_path("/abs/x.txt").unwrap(), "abs\\x.txt");
        assert_eq!(safe_path("C:\\win\\x").unwrap(), "C_\\win\\x");
        assert_eq!(safe_path("x.txt:evil").unwrap(), "x.txt_evil");
        assert_eq!(safe_path("nul.txt").unwrap(), "_nul.txt");
        assert_eq!(safe_path("com1").unwrap(), "_com1");
        assert_eq!(safe_path("끝점. ").unwrap(), "끝점._");
        assert_eq!(safe_path("a\u{202e}txt.exe").unwrap(), "a_txt.exe");
        assert_eq!(safe_path("./"), None);
    }
}
