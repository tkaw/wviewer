//! 画面の描画。

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph},
};

use ratatui::layout::Size;
use ratatui_image::sliced::{SignedPosition, SlicedImage};

use crate::app::{App, Focus};
use crate::config;
use crate::help;
use crate::loader::Format;
use crate::syntax;
use crate::width;

/// プレビュー領域の内側の高さを返す（スクロール計算用）。
pub fn preview_height(area: Rect) -> usize {
    // 下端のステータス行と枠線の上下を引く
    area.height.saturating_sub(3) as usize
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    let [main, status] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(frame.area());

    let cfg = config::get();
    if app.dual {
        let p = cfg.file_pane_percent;
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(p), Constraint::Percentage(100 - p)])
                .areas(main);
        if app.bookmark_list.is_some() {
            draw_bookmarks(frame, app, left);
        } else if app.grep.active {
            draw_results(frame, app, left);
        } else {
            draw_files(frame, app, left);
        }
        draw_preview(frame, app, right);
    } else if app.bookmark_list.is_some() {
        draw_bookmarks(frame, app, main);
    } else if app.focus == Focus::Results {
        draw_results(frame, app, main);
    } else {
        draw_preview(frame, app, main);
    }

    let info = app.status_text();
    let help = cfg.keys.help();
    let text =
        if app.search.input.is_some() || app.grep.input.is_some() || app.bookmark_name.is_some() {
            format!(" {info}")
        } else if app.bookmark_list.is_some() {
            let hint =
                "Enter:移動 Ins:追加 F2:名前 Del:外す C-↑/C-↓:並べ替え 文字:絞り込み Esc:閉じる";
            if info.is_empty() {
                format!(" {hint}")
            } else {
                format!(" {info} {} {hint}", cfg.glyphs().vbar)
            }
        } else if info.is_empty() {
            format!(" {help}")
        } else {
            format!(" {info} {} {help}", cfg.glyphs().vbar)
        };
    frame.render_widget(
        Paragraph::new(width::sanitize(&text, 1)).style(
            Style::default()
                .fg(cfg.colors.status_fg)
                .bg(cfg.colors.status_bg),
        ),
        status,
    );

    if app.help.is_some() {
        draw_help(frame, app, main);
    }
}

/// キー操作のヘルプを画面の中央に重ねて描く。
fn draw_help(frame: &mut Frame, app: &mut App, area: Rect) {
    let cfg = config::get();
    let lines = help::lines(&help::tui(&cfg.keys));
    let content_width = lines.iter().map(|l| width::width(l)).max().unwrap_or(0) as u16;
    let w = (content_width + 4).min(area.width);
    let h = (lines.len() as u16 + 2).min(area.height);
    let rect = Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    };
    let visible = h.saturating_sub(2) as usize;
    let top = app
        .help
        .unwrap_or(0)
        .min(lines.len().saturating_sub(visible));
    app.help = Some(top);

    let close = cfg.keys.label(crate::app::Key::Help).unwrap_or_default();
    let more = if lines.len() > visible {
        format!(" {}/{} ", top + visible, lines.len())
    } else {
        String::new()
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_set(cfg.glyphs().border)
        .border_style(Style::default().fg(cfg.colors.border_focused))
        .title(" キー操作 ")
        .title_bottom(Line::from(format!(" {close} か Esc で閉じる{more}")).right_aligned());
    let text: Vec<Line> = lines
        .iter()
        .skip(top)
        .take(visible)
        .map(|l| {
            if l.starts_with(' ') {
                Line::raw(width::sanitize(l, 1))
            } else {
                Line::styled(
                    width::sanitize(l, 1),
                    Style::default().add_modifier(Modifier::BOLD),
                )
            }
        })
        .collect();
    frame.render_widget(Clear, rect);
    // 左隣の全角文字は枠の桁まで覆ってしまうので消す
    if rect.x > area.x {
        let buf = frame.buffer_mut();
        for y in rect.y..rect.y + rect.height {
            let cell = &mut buf[(rect.x - 1, y)];
            if width::width(cell.symbol()) > 1 {
                cell.set_symbol(" ");
            }
        }
    }
    frame.render_widget(
        Paragraph::new(text).block(block).style(Style::default()),
        rect,
    );
}

fn pane_block(title: String, focused: bool) -> Block<'static> {
    let cfg = config::get();
    let style = if focused {
        Style::default().fg(cfg.colors.border_focused)
    } else {
        Style::default().fg(cfg.colors.border)
    };
    Block::default()
        .borders(Borders::ALL)
        .border_set(cfg.glyphs().border)
        .border_style(style)
        .title(width::sanitize(&title, 1))
}

/// 検索語に一致する部分を強調した行を作る（大文字小文字は区別しない）。
/// `syntax` はソースコードの色の範囲（色付けしない時は空）。
fn highlight<'a>(line: &'a str, query: &str, syntax: &[syntax::Span]) -> Line<'a> {
    let marks = match_ranges(line, query);
    if marks.is_empty() && syntax.is_empty() {
        return Line::raw(line);
    }
    let colors = &config::get().colors;
    let mark = Style::default().fg(colors.match_fg).bg(colors.match_bg);
    let spans: Vec<Span> = syntax::segments(line.len(), syntax, &marks)
        .into_iter()
        .map(|(start, end, class, marked)| {
            let style = match (marked, class) {
                (true, _) => mark,
                (false, Some(c)) => Style::default().fg(colors.syntax(c)),
                (false, None) => Style::default(),
            };
            Span::styled(&line[start..end], style)
        })
        .collect();
    Line::from(spans)
}

/// 大文字小文字を区別せずに `query` が現れる範囲（バイト位置）。
fn match_ranges(line: &str, query: &str) -> Vec<(usize, usize)> {
    let lower = line.to_lowercase();
    let q = query.to_lowercase();
    // 小文字化でバイト長が変わる行は位置がずれるので強調しない
    if q.is_empty() || lower.len() != line.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut pos = 0;
    for (start, _) in lower.match_indices(&q) {
        if start < pos {
            continue;
        }
        out.push((start, start + q.len()));
        pos = start + q.len();
    }
    out
}

fn draw_files(frame: &mut Frame, app: &App, area: Rect) {
    let colors = &config::get().colors;
    let items: Vec<ListItem> = app
        .entries
        .iter()
        .map(|e| {
            let name = if e.is_dir {
                Span::styled(
                    width::sanitize(&format!("{}/", e.name), 1),
                    Style::default().fg(colors.directory),
                )
            } else {
                Span::raw(width::sanitize(&e.name, 1))
            };
            // 見えない文字や向きを変える文字で見せかけた名前には、赤い ! を付ける
            if crate::sanitize::is_suspicious(&e.name) {
                ListItem::new(Line::from(vec![
                    Span::styled("! ", Style::default().fg(Color::Red)),
                    name,
                ]))
            } else {
                ListItem::new(Line::from(name))
            }
        })
        .collect();
    let list = List::new(items)
        .block(pane_block(
            app.dir.display().to_string(),
            app.focus == Focus::Files,
        ))
        .highlight_style(selection_style(colors));
    let mut state = ListState::default().with_selected(Some(app.selected));
    frame.render_stateful_widget(list, area, &mut state);
}

/// 横断検索の結果一覧。ファイル名の見出しの下に、一致した行を並べる。
///
/// 一致は1万件まであり得るので、行を作るのは画面に見えている分だけにする。
fn draw_results(frame: &mut Frame, app: &App, area: Rect) {
    let colors = &config::get().colors;
    let g = &app.grep;
    let block = pane_block(
        format!("全体検索「{}」 {}", g.query, g.root.display()),
        app.focus == Focus::Results,
    );
    let height = block.inner(area).height as usize;

    // 選んでいる一致が何行目か（見出しの行も数える）
    let mut selected_row = None;
    let mut rows: usize = 0;
    let mut last_file = None;
    for (i, hit) in g.hits.iter().enumerate() {
        if last_file != Some(hit.file) {
            last_file = Some(hit.file);
            rows += 1;
        }
        if i == g.selected {
            selected_row = Some(rows);
            break;
        }
        rows += 1;
    }
    // 選んだ行が画面の下端に来るように見せる（List に任せた時と同じ位置）
    let top = selected_row.map_or(0, |r: usize| (r + 1).saturating_sub(height.max(1)));

    let mut items = Vec::new();
    let mut row = 0;
    let mut last_file = None;
    for hit in &g.hits {
        if row >= top + height {
            break;
        }
        if last_file != Some(hit.file) {
            last_file = Some(hit.file);
            if row >= top {
                items.push(
                    ListItem::new(width::sanitize(&g.display_path(hit.file), 1)).style(
                        Style::default()
                            .fg(colors.directory)
                            .add_modifier(Modifier::BOLD),
                    ),
                );
            }
            row += 1;
            if row >= top + height {
                break;
            }
        }
        if row >= top {
            let mut line = highlight(&hit.text, &g.query, &[]);
            line.spans
                .insert(0, Span::raw(format!("{:>5}: ", hit.line + 1)));
            items.push(ListItem::new(line));
        }
        row += 1;
    }
    if g.hits.is_empty() {
        let text = if g.searching() {
            "検索中…"
        } else {
            "見つかりません"
        };
        items.push(ListItem::new(text));
    }
    let list = List::new(items)
        .block(block)
        .highlight_style(selection_style(colors));
    let mut state = ListState::default().with_selected(selected_row.map(|r| r - top));
    frame.render_stateful_widget(list, area, &mut state);
}

/// ブックマークの一覧。先頭の 9 件には数字キーの番号を付ける。
/// 見つからないフォルダ（消した、つないでいないドライブ）は暗くして「（見つかりません）」と出す。
fn draw_bookmarks(frame: &mut Frame, app: &App, area: Rect) {
    let colors = &config::get().colors;
    let Some(list) = &app.bookmark_list else {
        return;
    };
    let title = if list.filter.is_empty() {
        "ブックマーク".to_owned()
    } else {
        format!("ブックマーク 絞り込み: {}", list.filter)
    };
    let block = pane_block(title, true);
    let height = block.inner(area).height as usize;
    let matches = app.bookmark_matches();
    let selected = list.selected.min(matches.len().saturating_sub(1));
    // 見えている分だけ作る（フォルダがあるかを確かめるのも見えている分だけ）
    let top = (selected + 1).saturating_sub(height.max(1));
    let items: Vec<ListItem> = matches
        .iter()
        .skip(top)
        .take(height.max(1))
        .map(|&i| {
            let b = &app.bookmarks.items()[i];
            let num = if i < 9 {
                format!("{} ", i + 1)
            } else {
                "  ".to_owned()
            };
            let mut spans = vec![Span::raw(num)];
            let label = width::sanitize(&b.label(), 1);
            let missing = !b.path.is_dir();
            let dim = Style::default().fg(Color::DarkGray);
            if missing {
                spans.push(Span::styled(label, dim));
                spans.push(Span::styled("（見つかりません）", dim));
            } else {
                spans.push(Span::styled(label, Style::default().fg(colors.directory)));
                if b.name.is_some() {
                    spans.push(Span::styled(
                        format!("  {}", width::sanitize(&b.path.display().to_string(), 1)),
                        dim,
                    ));
                }
            }
            ListItem::new(Line::from(spans))
        })
        .collect();
    let empty = items.is_empty();
    let mut list_widget = List::new(items)
        .block(block)
        .highlight_style(selection_style(colors));
    if empty {
        let text = if app.bookmarks.items().is_empty() {
            "ブックマークはありません（Insert でいまのフォルダを加えます）"
        } else {
            "一致するものはありません"
        };
        list_widget =
            List::new(vec![ListItem::new(text)]).block(pane_block("ブックマーク".to_owned(), true));
    }
    let mut state = ListState::default().with_selected((!empty).then_some(selected - top));
    frame.render_stateful_widget(list_widget, area, &mut state);
}

fn selection_style(colors: &config::Colors) -> Style {
    match (colors.selection_fg, colors.selection_bg) {
        (None, None) => Style::default().add_modifier(Modifier::REVERSED),
        (fg, bg) => {
            let mut style = Style::default();
            if let Some(fg) = fg {
                style = style.fg(fg);
            }
            if let Some(bg) = bg {
                style = style.bg(bg);
            }
            style
        }
    }
}

fn draw_preview(frame: &mut Frame, app: &mut App, area: Rect) {
    let title = app.preview_title();
    let block = pane_block(title, app.focus == Focus::Preview);
    let inner = block.inner(area);
    let height = inner.height as usize;
    let top = app.preview_scroll;

    // 画像は文字の上に重なって出る端末があるので、ヘルプを重ねている間は描かない
    let images = app.help.is_none();

    // 画像ファイルはプレビュー全体に1枚だけ描く
    if app.format == Some(Format::Image) && app.images.enabled() {
        frame.render_widget(block, area);
        if !images {
            return;
        }
        let size = Size::new(inner.width, inner.height);
        match app.images.protocol(0, size) {
            Some(p) => {
                frame.render_widget(SlicedImage::new(p, SignedPosition::from((0, 0))), inner)
            }
            None => frame.render_widget(Paragraph::new("画像を表示できませんでした"), inner),
        }
        return;
    }

    // 見えている画像ごとに描画データを用意し、描けるものはその行の文字を消す
    let mut drawn = Vec::new();
    for slot in app.image_slots.clone() {
        if !images {
            break;
        }
        let visible = slot.line < top + height && slot.line + slot.rows > top;
        if !visible {
            continue;
        }
        let size = Size::new(inner.width, slot.rows as u16);
        if app.images.protocol(slot.image, size).is_some() {
            drawn.push(slot);
        }
    }
    // ソースコードの色は見えている行の分だけ決める（裏で読み終えていない所は色なし）
    if let Some(h) = &mut app.syntax {
        h.clear_waiting();
    }
    let all = &app.preview_lines;
    let get = |i: usize| all.get(i);
    let lines: Vec<Line> = all
        .iter()
        .enumerate()
        .skip(top)
        .take(height)
        .map(|(i, l)| {
            if drawn.iter().any(|s| i >= s.line && i < s.line + s.rows) {
                Line::default()
            } else {
                let colors = app
                    .syntax
                    .as_mut()
                    .and_then(|h| h.line(i, &get))
                    .unwrap_or_default();
                // 横スクロールは全角文字の途中でも桁がずれないよう自前で切る
                width::skip_columns(highlight(l, &app.search.query, colors), app.preview_hscroll)
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines).block(block), area);

    for slot in drawn {
        let size = Size::new(inner.width, slot.rows as u16);
        if let Some(p) = app.images.protocol(slot.image, size) {
            // 上にはみ出す画像は負の位置から描き、見えている部分だけが出る
            let y = (slot.line as i64 - top as i64).clamp(i16::MIN as i64, i16::MAX as i64) as i16;
            frame.render_widget(SlicedImage::new(p, SignedPosition::from((0, y))), inner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Key;
    use ratatui::style::Color;
    use ratatui::{Terminal, backend::TestBackend};

    fn render(app: &mut App, w: u16, h: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, &mut *app)).unwrap();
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

        let screen = render(&mut app, 80, 8);
        println!("{screen}");
        assert!(screen.contains("memo.md"));
        assert!(screen.contains("# メモ"));

        app.on_key(Key::ToggleLayout, 5);
        let screen = render(&mut app, 80, 8);
        println!("{screen}");
        assert!(!screen.contains(".."));
        assert!(screen.contains("日本語のテキスト"));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn wide_characters_stay_aligned_when_scrolled() {
        let dir = std::env::temp_dir().join(format!("wviewer-cjk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("t.txt"),
            "日本語の文章|\n品名\t単価|\nabcdefghijkl|\n",
        )
        .unwrap();
        let mut app = App::new(&dir.join("t.txt")).unwrap();

        let screen = render(&mut app, 30, 6);
        println!("{screen}");
        // タブは表示幅で8桁目にそろう
        assert!(screen.contains("│品名    単価|"));

        // 全角文字の途中から表示しても、後ろの文字の桁はずれない
        app.preview_hscroll = 3;
        let screen = render(&mut app, 30, 6);
        println!("{screen}");
        let lines: Vec<&str> = screen.lines().collect();
        assert!(lines[1].starts_with("│ 語の文章|"), "{}", lines[1]);
        assert!(lines[2].starts_with("│     単価|"), "{}", lines[2]);
        assert!(lines[3].starts_with("│defghijkl|"), "{}", lines[3]);
        // どの行も「|」が同じ桁に来る
        let col = |l: &str| width::width(&l[..l.find('|').unwrap()]);
        assert_eq!(col(lines[1]), col(lines[2]));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn renders_grep_results_grouped_by_file() {
        let dir = std::env::temp_dir().join(format!("wviewer-uigrep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "りんご\nみかん\nりんご飴\n").unwrap();
        std::fs::write(dir.join("b.md"), "# 果物\n\nりんごの話\n").unwrap();
        let mut app = App::new(&dir).unwrap();
        app.on_key(Key::Grep, 8);
        for c in "りんご".chars() {
            app.on_grep_input(crate::app::SearchInput::Char(c), 8);
        }
        app.on_grep_input(crate::app::SearchInput::Commit, 8);
        while app.grep.searching() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.poll_loading();
        }
        let screen = render(&mut app, 70, 10);
        println!("{screen}");
        assert!(screen.contains("│a.txt"));
        assert!(screen.contains("│    1: りんご"));
        assert!(screen.contains("│    3: りんご飴"));
        assert!(screen.contains("│b.md"));
        assert!(screen.contains("全体「りんご」1/3件（2ファイル）"));

        // 1画面表示でも結果一覧を出せる
        app.on_key(Key::ToggleLayout, 8);
        let screen = render(&mut app, 70, 10);
        println!("{screen}");
        assert!(screen.contains("│b.md"));
        app.on_key(Key::Enter, 8);
        let screen = render(&mut app, 70, 10);
        println!("{screen}");
        assert!(!screen.contains("│b.md"));
        assert!(screen.contains("a.txt"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn draws_only_visible_grep_results_when_far_down() {
        let dir = std::env::temp_dir().join(format!("wviewer-uigrep2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text: String = (0..300).map(|i| format!("hit {i}\n")).collect();
        std::fs::write(dir.join("a.txt"), &text).unwrap();
        std::fs::write(dir.join("b.txt"), &text).unwrap();
        let mut app = App::new(&dir).unwrap();
        app.on_key(Key::Grep, 8);
        for c in "hit".chars() {
            app.on_grep_input(crate::app::SearchInput::Char(c), 8);
        }
        app.on_grep_input(crate::app::SearchInput::Commit, 8);
        while app.grep.searching() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.poll_loading();
        }
        // b.txt の 5 行目（見出し2つを挟んで 306 行目）を選ぶ
        app.on_key(Key::Down, 8);
        for _ in 0..303 {
            app.on_key(Key::Down, 8);
        }
        assert_eq!(app.grep.selected, 304);
        let screen = render(&mut app, 70, 10);
        println!("{screen}");
        let lines: Vec<&str> = screen.lines().collect();
        // 選んだ行が一覧の下端に来て、その上に見出しと前の行が見える
        assert!(lines[7].starts_with("│    5: hit 4"), "{}", lines[7]);
        assert!(lines[2].starts_with("│b.txt"), "{}", lines[2]);
        assert!(lines[1].starts_with("│  300: hit 299"), "{}", lines[1]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn renders_bookmark_list_with_numbers() {
        let dir = std::env::temp_dir().join(format!("wviewer-ui-bm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let mut app = App::new(&dir).unwrap();
        app.bookmarks.add(&dir, Some("資料\u{202e}")).unwrap();
        app.bookmarks
            .add(&dir.join("gone"), Some("消えた"))
            .unwrap();
        app.dual = false;
        app.on_key(Key::Bookmarks, 8);
        let screen = render(&mut app, 100, 8);
        assert!(screen.contains("ブックマーク"), "{screen}");
        assert!(screen.contains("1 資料"), "{screen}");
        assert!(
            !screen.contains('\u{202e}'),
            "向きを変える文字はそのまま出さない"
        );
        assert!(screen.contains("（見つかりません）"), "{screen}");
        assert!(screen.contains("Enter:移動"), "{screen}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn source_code_is_colored_and_search_marks_win() {
        let dir = std::env::temp_dir().join(format!("wviewer-syntax-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.py"), "# 説明\ndef f():\n    return \"文字\"\n").unwrap();
        std::fs::write(dir.join("a.txt"), "# 説明\n").unwrap();
        let mut app = App::new(&dir.join("a.py")).unwrap();
        assert!(app.syntax.is_some());
        let fg_at = |app: &mut App, row: u16, text: &str| {
            let mut term = Terminal::new(TestBackend::new(30, 6)).unwrap();
            // 裏の読み取りが追いつくまでは色なしで描く
            for _ in 0..400 {
                term.draw(|f| draw(f, &mut *app)).unwrap();
                if !app.busy() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                app.poll_loading();
            }
            let buf = term.backend().buffer().clone();
            let x = (0..30)
                .find(|&x| {
                    buf[(x, row)].symbol() == &text[..text.chars().next().unwrap().len_utf8()]
                })
                .unwrap_or_else(|| panic!("{text} が {row} 行目にない"));
            (buf[(x, row)].fg, buf[(x, row)].bg)
        };
        let colors = &config::get().colors;
        let fg = |c| colors.syntax(c);
        assert_eq!(fg_at(&mut app, 1, "#").0, fg(syntax::Class::Comment));
        assert_eq!(fg_at(&mut app, 2, "def").0, fg(syntax::Class::Keyword));
        assert_eq!(fg_at(&mut app, 3, "文").0, fg(syntax::Class::String));
        // 検索で一致した所は、検索の色が勝つ
        app.search.query = "文字".into();
        assert_eq!(fg_at(&mut app, 3, "文"), (colors.match_fg, colors.match_bg));

        assert!(
            app.status_text().starts_with("Python"),
            "{}",
            app.status_text()
        );

        // ただの文章には色を付けない
        let mut app = App::new(&dir.join("a.txt")).unwrap();
        fg_at(&mut app, 1, "#");
        assert!(app.status_text().starts_with("テキスト"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn highlight_marks_matches_case_insensitively() {
        let line = highlight("Foo bar foo", "FOO", &[]);
        let texts: Vec<_> = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(texts, vec!["Foo", " bar ", "foo"]);
        assert_eq!(line.spans[0].style.bg, Some(Color::Yellow));
        assert_eq!(
            highlight("日本語の検索", "検索", &[]).spans[1].content,
            "検索"
        );
    }

    #[test]
    fn renders_excel_sheet_with_horizontal_scroll() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.xlsx");
        let mut app = App::new(&path).unwrap();
        let screen = render(&mut app, 60, 9);
        println!("{screen}");
        assert!(screen.contains("── 売上 ──"));
        assert!(screen.contains("2025-01-01          │ りんご │ 3    │ 120.5"));
        assert!(screen.contains("Excel 13行 │ ページ 1/3"));

        app.on_key(Key::ScrollRight, 6);
        let screen = render(&mut app, 60, 9);
        println!("{screen}");
        assert!(screen.contains("│ 3    │ 120.5"));
        assert!(!screen.contains("2025-01-01"));
    }

    #[test]
    fn draws_images_with_halfblocks() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");

        // 画像ファイル: プレビュー全体に描き、「[画像]」の文字は出さない
        let mut app = App::new(&fixtures.join("sample.png")).unwrap();
        app.images
            .set_picker(ratatui_image::picker::Picker::halfblocks());
        let screen = render(&mut app, 40, 12);
        println!("{screen}");
        assert!(screen.contains('▀') || screen.contains('▄'));
        assert!(!screen.contains("[画像]"));
        assert_eq!(
            app.status_text(),
            "画像（画像: 文字ブロック、i で切替、r で回転）"
        );

        // Word の中の画像: 画像の位置までスクロールすると描かれる
        let mut app = App::new(&fixtures.join("sample.docx")).unwrap();
        app.images
            .set_picker(ratatui_image::picker::Picker::halfblocks());
        let line = app.image_slots[0].line;
        app.preview_scroll = line - 2;
        let screen = render(&mut app, 40, 14);
        println!("{screen}");
        assert!(screen.contains('▀') || screen.contains('▄'));
        assert!(!screen.contains("[画像]"));

        // ヘルプを重ねている間は画像を描かない
        app.on_key(Key::Help, 12);
        let screen = render(&mut app, 40, 14);
        assert!(!screen.contains('▀') && !screen.contains('▄'), "{screen}");
        app.on_help_key(Key::Help, 12);

        // 画像の途中までスクロールしても落ちない
        app.preview_scroll = line + 3;
        render(&mut app, 40, 14);
    }

    #[test]
    fn help_overlay_lists_keys_and_scrolls() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.xlsx");
        let mut app = App::new(&path).unwrap();
        app.on_key(Key::Help, 20);
        let screen = render(&mut app, 80, 50);
        println!("{screen}");
        assert!(screen.contains("キー操作"));
        assert!(screen.contains("j Down"));
        assert!(screen.contains("このヘルプを開く / 閉じる"));
        assert!(screen.contains("? か Esc で閉じる"));

        // 狭い画面ではスクロールでき、行き過ぎない
        let screen = render(&mut app, 80, 12);
        println!("{screen}");
        assert!(screen.contains("移動"));
        assert!(!screen.contains("C-c"));
        app.on_help_key(Key::Bottom, 10);
        let screen = render(&mut app, 80, 12);
        println!("{screen}");
        assert!(screen.contains("C-c"));
        let bottom = app.help.unwrap();
        app.on_help_key(Key::Down, 10);
        render(&mut app, 80, 12);
        assert_eq!(app.help, Some(bottom));
        app.on_help_key(Key::Top, 10);
        assert_eq!(app.help, Some(0));

        // ヘルプの間はほかの操作をしない。q はヘルプを閉じるだけ
        app.on_help_key(Key::ToggleLayout, 10);
        assert!(app.help.is_some());
        app.on_help_key(Key::Quit, 10);
        assert!(app.help.is_none());
        assert!(!app.quit);
    }
}
