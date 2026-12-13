//! 表示幅（端末の桁数）の扱い。
//!
//! 日本語などの全角文字は2桁、結合文字は0桁を占める。ratatui と同じく
//! 書記素クラスタ（grapheme）単位で unicode-width の幅を数え、画面上の位置がずれないようにする。

use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// 文字列の表示幅。
pub fn width(s: &str) -> usize {
    // 表示できる ASCII だけなら1文字1桁（大きな表で何百万回も呼ばれるので速くしておく）
    if s.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return s.len();
    }
    s.graphemes(true).map(grapheme_width).sum()
}

fn grapheme_width(g: &str) -> usize {
    g.width()
}

/// 表示用に1行を整える。タブは表示幅で数えたタブ位置まで空白で埋め、
/// 制御文字・見えない文字・向きを変える文字（端末を乱したり、見せかけに使えたりするもの）は
/// 目に見える代わりの記号（␛、`<U+202E>` など）にする（`crate::sanitize`）。
pub fn sanitize(line: &str, tab_width: usize) -> String {
    if !crate::sanitize::needs(line) {
        return line.to_owned();
    }
    let tab_width = tab_width.max(1);
    let chars: Vec<char> = line.chars().collect();
    let escapes = crate::sanitize::escapes(&chars);
    let mut out = String::with_capacity(line.len() + 8);
    // 前のタブまでの桁数と、その後に足した部分の始まり（長い行でも数え直さない）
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

/// 表の 1 つのセルを 1 行にする。改行やタブは空白にし、ほかは `sanitize` と同じ。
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

/// 表示幅が `max` を超えるなら末尾を `ellipsis` にして切り詰める。
#[cfg(test)]
pub fn truncate(s: &str, max: usize, ellipsis: &str) -> String {
    if width(s) <= max {
        return s.to_owned();
    }
    cut(s, max, ellipsis)
}

/// `s` を表示幅 `max` に収まるよう切り、末尾を `ellipsis` にする。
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

/// 表示幅 `width` に合わせて切り詰め、足りない分を空白で埋める。
#[cfg(test)]
pub fn pad(s: &str, w: usize, ellipsis: &str) -> String {
    pad_measured(s, width(s), w, ellipsis)
}

/// 表示幅 `s_width` が分かっている `s` を `pad` する。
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

/// `s` を表示幅 `w` 以下の行に折り返す（表のセル用）。
///
/// 空白があればそこで折り、空白のない長い語や日本語は文字の境目で折る。
/// 行頭・行末の空白は落とす。
pub fn wrap(s: &str, w: usize) -> Vec<&str> {
    let w = w.max(1);
    if width(s) <= w {
        return vec![s];
    }
    let mut lines = Vec::new();
    // 今の行の始まり、幅、最後の空白（の始まりと、その後ろの語の始まり）
    let (mut start, mut used) = (0, 0);
    let mut space: Option<(usize, usize)> = None;
    for (i, g) in s.grapheme_indices(true) {
        let gw = grapheme_width(g);
        if g.trim().is_empty() {
            if used == 0 {
                // 行頭の空白は飛ばす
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
            // 前の行から持ち越した語が長すぎる時は、文字の境目で折る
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

/// 行の先頭 `skip` 桁を取り除く（横スクロール用）。
///
/// 全角文字の途中で切れる時は、その文字を空白に置き換えて桁位置を保つ。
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
                // 全角文字がスクロール位置をまたぐ: 見える半分を空白に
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
        assert_eq!(width("ｱｲｳ"), 3); // 半角カナ
        assert_eq!(width("が"), 2); // か + 濁点（結合文字）
        assert_eq!(width("Ｗｉｄｅ"), 8);
        assert_eq!(width(""), 0);
        assert_eq!(width("a\u{301}"), 1); // 結合文字つきの ASCII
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
        // 幅より広い文字も1行に1つは置く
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
        // 「本」の右半分から始まる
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
