//! 見えない文字・向きを変える文字を、目に見える代わりの記号にする。
//!
//! ファイル名や中身の文字で、端末を操ったり（エスケープシーケンス）、別のものに見せかけたり
//! （右から左への上書きで `fdp.exe` を `exe.pdf` に見せる、見えない文字で隠した指示）できないようにする。
//! 規則は wfiler（`wfiler-core/src/sanitize.rs`）と同じ。絵文字の結合や、アラビア文字・インドの文字の
//! ZWJ / ZWNJ、漢字の異体字セレクタなど、ふつうの文章で使われる場所では消さない。

/// 代わりの記号にする文字を含むか（含まなければ、そのまま表示してよい）。
pub fn needs(s: &str) -> bool {
    // 表示できる ASCII だけなら速く済ませる（大きな表で何百万回も呼ばれる）
    if s.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return false;
    }
    s.chars().any(is_hidden)
}

/// 見せかけに使える文字を含むか（ファイル一覧で `!` を付ける）。
pub fn is_suspicious(s: &str) -> bool {
    needs(s)
        && escapes(&s.chars().collect::<Vec<_>>())
            .iter()
            .any(Option::is_some)
}

/// 文字ごとの代わりの記号（そのままでよい文字は None）。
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

/// 見えない、または表示を乱す文字。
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

/// 制御文字は Unicode の制御記号（␛ など）、ほかは `<U+202E>` の形。
fn stand_in(c: char) -> String {
    match c {
        '\u{0}'..='\u{1F}' => char::from_u32(0x2400 + c as u32).unwrap_or('?').to_string(),
        '\u{7F}' => '\u{2421}'.to_string(),
        _ => format!("<U+{:04X}>", c as u32),
    }
}

/// ふつうの文章で、その場所なら意味のある使い方か。
fn allowed_in_context(chars: &[char], i: usize) -> bool {
    let c = chars[i];
    let prev = i.checked_sub(1).map(|p| chars[p]);
    let next = chars.get(i + 1).copied();
    match c {
        // 形の変わる文字（アラビア文字・インドの文字など）の間の ZWNJ / ZWJ
        '\u{200C}' | '\u{200D}'
            if prev.is_some_and(is_joining_script) && next.is_some_and(is_joining_script) =>
        {
            true
        }
        // 絵文字をつなぐ ZWJ: 👨‍👩‍👧, ❤️‍🔥, 🏳️‍🌈
        '\u{200D}' => {
            let before = match prev {
                Some('\u{FE0F}') => i.checked_sub(2).map(|p| chars[p]),
                p => p,
            };
            before.is_some_and(is_emoji_like) && next.is_some_and(is_emoji_like)
        }
        // 記号の後の、文字か絵文字かを選ぶセレクタ
        '\u{FE0E}' | '\u{FE0F}' => prev.is_some_and(|p| is_emoji_like(p) || is_keycap_base(p)),
        // 漢字の後の異体字セレクタ（葛󠄀）
        '\u{FE00}'..='\u{FE0D}' | '\u{E0100}'..='\u{E01EF}' => prev.is_some_and(is_ideograph),
        _ => false,
    }
}

/// 地域の旗（🏴 + タグ + 終わりのタグ。イングランドの旗など）のタグ文字。ほかのタグ文字は隠れた文字。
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
        // 右から左への上書きで exe.pdf に見せかけた名前
        assert!(is_suspicious("invoice\u{202E}fdp.exe"));
        assert_eq!(shown("a\u{202E}b"), "a<U+202E>b");
        assert_eq!(shown("x\u{1b}[31m"), "x␛[31m");
        assert_eq!(shown("見えない\u{200B}文字"), "見えない<U+200B>文字");
        // タグ文字で隠した文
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
