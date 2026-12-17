//! Display width (terminal columns).
//!
//! Full-width characters such as Japanese take two columns, combining characters zero. As ratatui does,
//! unicode-width widths are counted per grapheme cluster so that screen positions do not shift.

use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Display width of a string.
pub fn width(s: &str) -> usize {
    // Printable ASCII only is one column per character (kept fast: called millions of times for large tables)
    if s.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return s.len();
    }
    s.graphemes(true).map(grapheme_width).sum()
}

fn grapheme_width(g: &str) -> usize {
    g.width()
}

/// Tidy one line for display. Tabs are filled with spaces up to the tab stop counted in display width, and
/// control characters, invisible characters and direction-changing characters (which disturb the terminal or can be used to disguise)
/// become visible substitute symbols (␛, `<U+202E>` and so on) (`crate::sanitize`).
pub fn sanitize(line: &str, tab_width: usize) -> String {
    if !crate::sanitize::needs(line) {
        return line.to_owned();
    }
    let tab_width = tab_width.max(1);
    let chars: Vec<char> = line.chars().collect();
    let escapes = crate::sanitize::escapes(&chars);
    let mut out = String::with_capacity(line.len() + 8);
    // Columns up to the previous tab, and where the part added after it starts (so long lines are not counted again)
    let (mut col, mut seg) = (0, 0);
    for (c, e) in chars.iter().zip(escapes) {
        if *c == '\t' {
            col += width(&out[seg..]);
            let n = tab_width - col % tab_width;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
            seg = out.len();
        } else if let Some(e) = e {
            out.push_str(&e);
        } else {
            out.push(*c);
        }
    }
    out
}

/// Turn one table cell into one line. Line breaks and tabs become spaces; the rest as in `sanitize`.
pub fn flatten(s: &str) -> String {
    let t = s.trim();
    if !crate::sanitize::needs(t) {
        return t.to_owned();
    }
    let t: String = t
        .chars()
        .map(|c| {
            if matches!(c, '\n' | '\r' | '\t') {
                ' '
            } else {
                c
            }
        })
        .collect();
    sanitize(t.trim(), 1)
}

/// If the display width exceeds `max`, cut it and end with `ellipsis`.
#[cfg(test)]
pub fn truncate(s: &str, max: usize, ellipsis: &str) -> String {
    if width(s) <= max {
        return s.to_owned();
    }
    cut(s, max, ellipsis)
}

/// Cut `s` to fit display width `max`, ending with `ellipsis`.
fn cut(s: &str, max: usize, ellipsis: &str) -> String {
    let room = max.saturating_sub(width(ellipsis));
    let mut out = String::new();
    let mut used = 0;
    for g in s.graphemes(true) {
        let w = grapheme_width(g);
        if used + w > room {
            break;
        }
        out.push_str(g);
        used += w;
    }
    out.push_str(ellipsis);
    out
}

/// Cut to display width `width` and pad what is missing with spaces.
#[cfg(test)]
pub fn pad(s: &str, w: usize, ellipsis: &str) -> String {
    pad_measured(s, width(s), w, ellipsis)
}

/// `pad` an `s` whose display width `s_width` is known.
pub fn pad_measured(s: &str, s_width: usize, w: usize, ellipsis: &str) -> String {
    let (mut out, used) = if s_width <= w {
        let mut out = String::with_capacity(s.len() + w - s_width);
        out.push_str(s);
        (out, s_width)
    } else {
        let out = cut(s, w, ellipsis);
        let used = width(&out);
        (out, used)
    };
    out.extend(std::iter::repeat_n(' ', w.saturating_sub(used)));
    out
}

/// Wrap `s` into lines no wider than display width `w` (for table cells).
///
/// Break at spaces where there are any; long words without spaces and Japanese break between characters.
/// Spaces at the start and end of lines are dropped.
pub fn wrap(s: &str, w: usize) -> Vec<&str> {
    let w = w.max(1);
    if width(s) <= w {
        return vec![s];
    }
    let mut lines = Vec::new();
    // Start and width of the current line, last space (its start, and the start of the word after it)
    let (mut start, mut used) = (0, 0);
    let mut space: Option<(usize, usize)> = None;
    for (i, g) in s.grapheme_indices(true) {
        let gw = grapheme_width(g);
        if g.trim().is_empty() {
            if used == 0 {
                // Skip spaces at the start of a line
                start = i + g.len();
            } else {
                space = Some((i, i + g.len()));
                used += gw;
            }
            continue;
        }
        if used + gw > w && used > 0 {
            match space.take() {
                Some((end, next)) if !s[start..end].trim_end().is_empty() => {
                    lines.push(s[start..end].trim_end());
                    start = next;
                    used = width(&s[start..i]);
                }
                _ => {
                    lines.push(s[start..i].trim_end());
                    start = i;
                    used = 0;
                }
            }
            // When a word carried over from the previous line is too long, break between characters
            if used + gw > w && used > 0 {
                lines.push(s[start..i].trim_end());
                start = i;
                used = 0;
            }
        }
        if used == 0 {
            start = i;
        }
        used += gw;
    }
    let rest = s[start..].trim_end();
    if !rest.is_empty() || lines.is_empty() {
        lines.push(rest);
    }
    lines
}

/// Remove the first `skip` columns of a line (for horizontal scrolling).
///
/// When the cut falls in the middle of a full-width character, that character becomes a space to keep columns in place.
pub fn skip_columns(line: Line<'_>, skip: usize) -> Line<'_> {
    if skip == 0 {
        return line;
    }
    let mut col = 0;
    let mut spans = Vec::new();
    for span in line.spans {
        let mut text = String::new();
        for g in span.content.graphemes(true) {
            let w = grapheme_width(g);
            if col >= skip {
                text.push_str(g);
            } else if col + w > skip {
                // A full-width character straddles the scroll position: its visible half becomes a space
                text.extend(std::iter::repeat_n(' ', col + w - skip));
            }
            col += w;
        }
        if !text.is_empty() {
            spans.push(Span::styled(text, span.style));
        }
    }
    Line::from(spans).style(line.style)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_wide_and_combining_characters() {
        assert_eq!(width("abc"), 3);
        assert_eq!(width("日本語"), 6);
        assert_eq!(width("ｱｲｳ"), 3); // half-width katakana
        assert_eq!(width("が"), 2); // ka + dakuten (combining character)
        assert_eq!(width("Ｗｉｄｅ"), 8);
        assert_eq!(width(""), 0);
        assert_eq!(width("a\u{301}"), 1); // ASCII with a combining character
    }

    #[test]
    fn tabs_expand_by_display_width() {
        assert_eq!(sanitize("a\tb", 4), "a   b");
        assert_eq!(sanitize("日本\tb", 4), "日本    b");
        assert_eq!(sanitize("日本語\tb", 4), "日本語  b");
        assert_eq!(sanitize("x\x1b[31my", 4), "x␛[31my");
        assert_eq!(sanitize("a\u{202E}b\tc", 4), "a<U+202E>b  c");
        assert_eq!(flatten(" a\nb\u{200B} "), "a b<U+200B>");
        assert_eq!(sanitize("改行なし", 4), "改行なし");
    }

    #[test]
    fn truncate_and_pad_respect_wide_characters() {
        assert_eq!(truncate("あいうえお", 6, "…"), "あい…");
        assert_eq!(truncate("あいうえお", 5, "…"), "あい…");
        assert_eq!(truncate("あいうえお", 5, "..."), "あ...");
        assert_eq!(pad("あいうえお", 6, "…"), "あい… ");
        assert_eq!(pad("ab", 4, "…"), "ab  ");
        assert_eq!(width(&pad("漢字かな", 7, "…")), 7);
    }

    #[test]
    fn wrap_breaks_at_spaces_or_characters() {
        assert_eq!(wrap("short", 10), vec!["short"]);
        assert_eq!(wrap("", 10), vec![""]);
        assert_eq!(
            wrap("the quick brown fox", 10),
            vec!["the quick", "brown fox"]
        );
        assert_eq!(wrap("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
        assert_eq!(wrap("あいうえおか", 5), vec!["あい", "うえ", "おか"]);
        assert_eq!(wrap("ab cdefghijk", 4), vec!["ab", "cdef", "ghij", "k"]);
        assert_eq!(wrap("日本語 text here", 7), vec!["日本語", "text", "here"]);
        assert_eq!(wrap("a    b", 2), vec!["a", "b"]);
        // A character wider than the width still gets one per line
        assert_eq!(wrap("あい", 1), vec!["あ", "い"]);
        for (s, w) in [
            ("長い説明文 with some English words と日本語", 9),
            ("x y z", 1),
        ] {
            for l in wrap(s, w) {
                assert!(width(l) <= w.max(2), "{l:?}");
            }
        }
    }

    #[test]
    fn skip_columns_keeps_alignment_inside_wide_characters() {
        let text = |l: Line| {
            l.spans
                .iter()
                .map(|s| s.content.to_string())
                .collect::<String>()
        };
        assert_eq!(text(skip_columns(Line::raw("日本語abc"), 2)), "本語abc");
        // Starts from the right half of "本"
        assert_eq!(text(skip_columns(Line::raw("日本語abc"), 3)), " 語abc");
        assert_eq!(text(skip_columns(Line::raw("日本語abc"), 7)), "bc");
        assert_eq!(text(skip_columns(Line::raw("短い"), 10)), "");

        let line = Line::from(vec![
            Span::raw("ab"),
            Span::styled("検索", ratatui::style::Style::default().bold()),
            Span::raw("cd"),
        ]);
        let out = skip_columns(line, 3);
        assert_eq!(out.spans[0].content, " 索");
        assert!(
            out.spans[0]
                .style
                .add_modifier
                .contains(ratatui::style::Modifier::BOLD)
        );
        assert_eq!(out.spans[1].content, "cd");
    }
}
