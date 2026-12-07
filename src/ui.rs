//! 画面の描画。

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph},
};

use crate::app::{App, Focus};

const HELP: &str = "q:終了 Tab:左右 v:1/2画面 /:検索 n/N:次/前 [/]:ページ </>:横";

/// プレビュー領域の内側の高さを返す（スクロール計算用）。
pub fn preview_height(area: Rect) -> usize {
    // 下端のステータス行と枠線の上下を引く
    area.height.saturating_sub(3) as usize
}

pub fn draw(frame: &mut Frame, app: &App) {
    let [main, status] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(frame.area());

    if app.dual {
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(30), Constraint::Percentage(70)])
                .areas(main);
        draw_files(frame, app, left);
        draw_preview(frame, app, right);
    } else {
        draw_preview(frame, app, main);
    }

    let info = app.status_text();
    let text = if app.search.input.is_some() {
        format!(" {info}")
    } else if info.is_empty() {
        format!(" {HELP}")
    } else {
        format!(" {info} │ {HELP}")
    };
    frame.render_widget(
        Paragraph::new(text).style(Style::default().fg(Color::Black).bg(Color::Gray)),
        status,
    );
}

fn pane_block(title: String, focused: bool) -> Block<'static> {
    let style = if focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    Block::default()
        .borders(Borders::ALL)
        .border_style(style)
        .title(title)
}

/// 検索語に一致する部分を強調した行を作る（大文字小文字は区別しない）。
fn highlight<'a>(line: &'a str, query: &str) -> Line<'a> {
    let lower = line.to_lowercase();
    let q = query.to_lowercase();
    // 小文字化でバイト長が変わる行は位置がずれるので強調しない
    if q.is_empty() || lower.len() != line.len() {
        return Line::raw(line);
    }
    let style = Style::default().fg(Color::Black).bg(Color::Yellow);
    let mut spans = Vec::new();
    let mut pos = 0;
    for (start, _) in lower.match_indices(&q) {
        if start < pos {
            continue;
        }
        spans.push(Span::raw(&line[pos..start]));
        spans.push(Span::styled(&line[start..start + q.len()], style));
        pos = start + q.len();
    }
    spans.push(Span::raw(&line[pos..]));
    Line::from(spans)
}

fn draw_files(frame: &mut Frame, app: &App, area: Rect) {
    let items: Vec<ListItem> = app
        .entries
        .iter()
        .map(|e| {
            if e.is_dir {
                ListItem::new(format!("{}/", e.name)).style(Style::default().fg(Color::Blue))
            } else {
                ListItem::new(e.name.clone())
            }
        })
        .collect();
    let list = List::new(items)
        .block(pane_block(
            app.dir.display().to_string(),
            app.focus == Focus::Files,
        ))
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED));
    let mut state = ListState::default().with_selected(Some(app.selected));
    frame.render_stateful_widget(list, area, &mut state);
}

fn draw_preview(frame: &mut Frame, app: &App, area: Rect) {
    let title = app
        .selected_entry()
        .map(|e| e.name.clone())
        .unwrap_or_default();
    let height = area.height.saturating_sub(2) as usize;
    let lines: Vec<Line> = app
        .preview_lines
        .iter()
        .skip(app.preview_scroll)
        .take(height)
        .map(|l| highlight(l, &app.search.query))
        .collect();
    frame.render_widget(
        Paragraph::new(lines)
            .scroll((0, app.preview_hscroll.min(u16::MAX as usize) as u16))
            .block(pane_block(title, app.focus == Focus::Preview)),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Key;
    use ratatui::{Terminal, backend::TestBackend};

    fn render(app: &App, w: u16, h: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        let buf = term.backend().buffer().clone();
        let mut out = Vec::new();
        for y in 0..h {
            let mut line = String::new();
            let mut x = 0;
            while x < w {
                let sym = buf[(x, y)].symbol();
                line.push_str(sym);
                // 全角文字の後ろの継続セルは読み飛ばす
                x += unicode_width::UnicodeWidthStr::width(sym).max(1) as u16;
            }
            out.push(line.trim_end().to_owned());
        }
        out.join("\n")
    }

    #[test]
    fn renders_dual_and_single_pane() {
        let dir = std::env::temp_dir().join(format!("wviewer-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("memo.md"), "# メモ\n日本語のテキスト\n").unwrap();
        let mut app = App::new(&dir).unwrap();
        app.on_key(Key::Down, 5);

        let screen = render(&app, 80, 8);
        println!("{screen}");
        assert!(screen.contains("memo.md"));
        assert!(screen.contains("# メモ"));

        app.on_key(Key::ToggleLayout, 5);
        let screen = render(&app, 80, 8);
        println!("{screen}");
        assert!(!screen.contains(".."));
        assert!(screen.contains("日本語のテキスト"));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn highlight_marks_matches_case_insensitively() {
        let line = highlight("Foo bar foo", "FOO");
        let texts: Vec<_> = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(texts, vec!["", "Foo", " bar ", "foo", ""]);
        assert_eq!(line.spans[1].style.bg, Some(Color::Yellow));
        assert_eq!(highlight("日本語の検索", "検索").spans[1].content, "検索");
    }

    #[test]
    fn renders_excel_sheet_with_horizontal_scroll() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.xlsx");
        let mut app = App::new(&path).unwrap();
        let screen = render(&app, 60, 9);
        println!("{screen}");
        assert!(screen.contains("── 売上 ──"));
        assert!(screen.contains("2025-01-01          │ りんご │ 3    │ 120.5"));
        assert!(screen.contains("Excel 13行 │ ページ 1/3"));

        app.on_key(Key::ScrollRight, 6);
        let screen = render(&app, 60, 9);
        println!("{screen}");
        assert!(screen.contains("│ 3    │ 120.5"));
        assert!(!screen.contains("2025-01-01"));
    }
}
