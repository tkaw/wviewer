//! Turn invisible and direction-changing characters into visible substitute symbols.
//!
//! So that file names and contents cannot control the terminal (escape sequences) or disguise themselves
//! (right-to-left override making `fdp.exe` look like `exe.pdf`, instructions hidden with invisible characters).
//! Rules are the same as wfiler (`wfiler-core/src/sanitize.rs`). Characters are kept where ordinary text uses them,
//! such as emoji joining, ZWJ / ZWNJ in Arabic and Indic scripts, and variation selectors after kanji.

/// Whether it contains characters to replace with symbols (if not, it may be shown as is).
pub fn needs(s: &str) -> bool {
    // Finish quickly for printable ASCII only (called millions of times for large tables)
    if s.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return false;
    }
    s.chars().any(is_hidden)
}

/// Whether it contains characters usable for disguise (marked with `!` in the file list).
pub fn is_suspicious(s: &str) -> bool {
    needs(s)
        && escapes(&s.chars().collect::<Vec<_>>())
            .iter()
            .any(Option::is_some)
}

/// Substitute symbol per character (None for characters that may stay).
pub fn escapes(chars: &[char]) -> Vec<Option<String>> {
    let tags_ok = allowed_tags(chars);
    (0..chars.len())
        .map(|i| {
            let c = chars[i];
            if !is_hidden(c) || tags_ok[i] || allowed_in_context(chars, i) {
                None
            } else {
                Some(stand_in(c))
            }
        })
        .collect()
}

/// Invisible characters, or characters that disturb the display.
fn is_hidden(c: char) -> bool {
    matches!(c,
        '\u{0}'..='\u{1F}' | '\u{7F}'..='\u{9F}'
        | '\u{AD}' | '\u{34F}' | '\u{61C}'
        | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}'
        | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}'
        | '\u{3164}' | '\u{FFA0}'
        | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}'
        | '\u{FFF0}'..='\u{FFFB}' | '\u{FFFE}' | '\u{FFFF}'
        | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}'
        | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// Control characters become Unicode control pictures (␛ and so on), others the `<U+202E>` form.
fn stand_in(c: char) -> String {
    match c {
        '\u{0}'..='\u{1F}' => char::from_u32(0x2400 + c as u32).unwrap_or('?').to_string(),
        '\u{7F}' => '\u{2421}'.to_string(),
        _ => format!("<U+{:04X}>", c as u32),
    }
}

/// Whether it is a meaningful use in ordinary text at that position.
fn allowed_in_context(chars: &[char], i: usize) -> bool {
    let c = chars[i];
    let prev = i.checked_sub(1).map(|p| chars[p]);
    let next = chars.get(i + 1).copied();
    match c {
        // ZWNJ / ZWJ between shaping characters (Arabic, Indic scripts and so on)
        '\u{200C}' | '\u{200D}'
            if prev.is_some_and(is_joining_script) && next.is_some_and(is_joining_script) =>
        {
            true
        }
        // ZWJ joining emoji: 👨‍👩‍👧, ❤️‍🔥, 🏳️‍🌈
        '\u{200D}' => {
            let before = match prev {
                Some('\u{FE0F}') => i.checked_sub(2).map(|p| chars[p]),
                p => p,
            };
            before.is_some_and(is_emoji_like) && next.is_some_and(is_emoji_like)
        }
        // Selector choosing text or emoji presentation after a symbol
        '\u{FE0E}' | '\u{FE0F}' => prev.is_some_and(|p| is_emoji_like(p) || is_keycap_base(p)),
        // Variation selector after a kanji (葛󠄀)
        '\u{FE00}'..='\u{FE0D}' | '\u{E0100}'..='\u{E01EF}' => prev.is_some_and(is_ideograph),
        _ => false,
    }
}

/// Tag characters in subdivision flags (🏴 + tags + cancel tag, such as the flag of England). Other tag characters are hidden text.
fn allowed_tags(chars: &[char]) -> Vec<bool> {
    let mut ok = vec![false; chars.len()];
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\u{1F3F4}' {
            let start = i + 1;
            let mut j = start;
            while j < chars.len()
                && matches!(chars[j], '\u{E0030}'..='\u{E0039}' | '\u{E0061}'..='\u{E007A}')
            {
                j += 1;
            }
            let len = j - start;
            if (2..=6).contains(&len) && chars.get(j) == Some(&'\u{E007F}') {
                ok[start..=j].iter_mut().for_each(|b| *b = true);
                i = j;
            }
        }
        i += 1;
    }
    ok
}

fn is_joining_script(c: char) -> bool {
    matches!(c, '\u{0600}'..='\u{08FF}' | '\u{0900}'..='\u{0DFF}' | '\u{0F00}'..='\u{109F}')
        && !is_hidden(c)
}

fn is_emoji_like(c: char) -> bool {
    matches!(c,
        '\u{00A9}' | '\u{00AE}' | '\u{203C}' | '\u{2049}' | '\u{2122}' | '\u{2139}'
        | '\u{2194}'..='\u{21AA}' | '\u{2300}'..='\u{23FF}' | '\u{24C2}'
        | '\u{25AA}'..='\u{27BF}' | '\u{2934}' | '\u{2935}' | '\u{2B00}'..='\u{2BFF}'
        | '\u{3030}' | '\u{303D}' | '\u{3297}' | '\u{3299}'
        | '\u{1F000}'..='\u{1FAFF}'
    )
}

fn is_keycap_base(c: char) -> bool {
    c.is_ascii_digit() || c == '#' || c == '*'
}

fn is_ideograph(c: char) -> bool {
    matches!(c,
        '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}'
        | '\u{20000}'..='\u{3FFFF}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(s: &str) -> String {
        let chars: Vec<char> = s.chars().collect();
        chars
            .iter()
            .zip(escapes(&chars))
            .map(|(c, e)| e.unwrap_or_else(|| c.to_string()))
            .collect()
    }

    #[test]
    fn disguises_are_made_visible() {
        // Name disguised as exe.pdf with a right-to-left override
        assert!(is_suspicious("invoice\u{202E}fdp.exe"));
        assert_eq!(shown("a\u{202E}b"), "a<U+202E>b");
        assert_eq!(shown("x\u{1b}[31m"), "x␛[31m");
        assert_eq!(shown("見えない\u{200B}文字"), "見えない<U+200B>文字");
        // Text hidden with tag characters
        assert!(is_suspicious("hi\u{E0069}\u{E0067}"));
    }

    #[test]
    fn ordinary_text_is_left_alone() {
        for s in [
            "日本語のファイル名.pdf",
            "report (1).docx",
            "👨\u{200D}👩\u{200D}👧",
            "❤\u{FE0F}",
            "葛\u{E0100}城",
            "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
            "می\u{200C}خواهم",
        ] {
            assert!(!is_suspicious(s), "{s}");
        }
        assert!(!needs("plain ascii"));
    }
}
