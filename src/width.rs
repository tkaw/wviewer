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
/// その他の制御文字（端末を乱すもの）は空白にする。
pub fn sanitize(line: &str, tab_width: usize) -> String {
    if !line.chars().any(char::is_control) {
        return line.to_owned();
    }
    let tab_width = tab_width.max(1);
    let mut out = String::with_capacity(line.len());
    let mut col = 0;
    for g in line.graphemes(true) {
        if g == "\t" {
            let n = tab_width - col % tab_width;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else if g.chars().any(char::is_control) {
            out.push(' ');
            col += 1;
        } else {
            out.push_str(g);
            col += grapheme_width(g);
        }
    }
    out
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
        assert_eq!(sanitize("x\x1b[31my", 4), "x [31my");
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
