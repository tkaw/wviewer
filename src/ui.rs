//! Screen drawing.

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
use crate::lang::pick;
use crate::loader::Format;
use crate::syntax;
use crate::width;

/// Return the inner height of the preview area (for scroll calculation).
pub fn preview_height(area: Rect) -> usize {
    // Subtract the status line at the bottom and the top and bottom borders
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
        } else if app.recent_list.is_some() {
            draw_recent(frame, app, left);
        } else if app.grep.active {
            draw_results(frame, app, left);
        } else {
            draw_files(frame, app, left);
        }
        draw_preview(frame, app, right);
    } else if app.bookmark_list.is_some() {
        draw_bookmarks(frame, app, main);
    } else if app.recent_list.is_some() {
        draw_recent(frame, app, main);
    } else if app.focus == Focus::Results {
        draw_results(frame, app, main);
    } else {
        draw_preview(frame, app, main);
    }

    let info = app.status_text();
    let help = cfg.keys.help();
    let text = if app.search.input.is_some()
        || app.grep.input.is_some()
        || app.bookmark_name.is_some()
    {
        format!(" {info}")
    } else if app.bookmark_list.is_some() || app.recent_list.is_some() {
        let hint = if app.bookmark_list.is_some() {
            pick(
                "Enter:go Ins:add F2:rename Del:remove C-↑/C-↓:reorder type:filter Esc:close",
                "Enter:移動 Ins:追加 F2:名前 Del:外す C-↑/C-↓:並べ替え 文字:絞り込み Esc:閉じる",
            )
        } else {
            pick(
                "Enter:open Del:remove type:filter Esc:close",
                "Enter:開く Del:外す 文字:絞り込み Esc:閉じる",
            )
        };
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

/// Draw the key help over the middle of the screen.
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
        .title(pick(" Keys ", " キー操作 "))
        .title_bottom(
            Line::from(tr!(
                " {close} or Esc to close{more}",
                " {close} か Esc で閉じる{more}"
            ))
            .right_aligned(),
        );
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
    // A full-width character to the left would cover the border column, so clear it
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

/// Build a line with parts matching the search term highlighted (ignoring case).
/// `syntax` holds the source code color ranges (empty when not coloring).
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

/// Ranges (byte positions) where `query` appears, ignoring case.
fn match_ranges(line: &str, query: &str) -> Vec<(usize, usize)> {
    let lower = line.to_lowercase();
    let q = query.to_lowercase();
    // Lines whose byte length changes when lower-cased would have shifted positions, so they are not highlighted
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
            // Names disguised with invisible or direction-changing characters get a red !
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

/// Cross-file search results. Matching lines are listed under a file name heading.
///
/// There can be up to 10,000 matches, so only the lines visible on screen are built.
fn draw_results(frame: &mut Frame, app: &App, area: Rect) {
    let colors = &config::get().colors;
    let g = &app.grep;
    let block = pane_block(
        tr!(
            "Search all \"{}\" {}",
            "全体検索「{}」 {}",
            g.query,
            g.root.display()
        ),
        app.focus == Focus::Results,
    );
    let height = block.inner(area).height as usize;

    // Row of the selected match (heading rows counted too)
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
    // Show the selected row at the bottom of the screen (the same position as letting List do it)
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
            pick("Searching…", "検索中…")
        } else {
            pick("Not found", "見つかりません")
        };
        items.push(ListItem::new(text));
    }
    let list = List::new(items)
        .block(block)
        .highlight_style(selection_style(colors));
    let mut state = ListState::default().with_selected(selected_row.map(|r| r - top));
    frame.render_stateful_widget(list, area, &mut state);
}

/// Bookmark list. The first nine are numbered with their digit keys.
/// Folders that cannot be found (removed, drive not connected) are dimmed and marked "(not found)".
fn draw_bookmarks(frame: &mut Frame, app: &App, area: Rect) {
    let colors = &config::get().colors;
    let Some(list) = &app.bookmark_list else {
        return;
    };
    let title = if list.filter.is_empty() {
        pick("Bookmarks", "ブックマーク").to_owned()
    } else {
        tr!(
            "Bookmarks filter: {}",
            "ブックマーク 絞り込み: {}",
            list.filter
        )
    };
    let block = pane_block(title, true);
    let height = block.inner(area).height as usize;
    let matches = app.bookmark_matches();
    let selected = list.selected.min(matches.len().saturating_sub(1));
    // Build only what is visible (and check whether folders exist only for those)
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
                spans.push(Span::styled(pick("(not found)", "（見つかりません）"), dim));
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
            pick(
                "No bookmarks (Insert adds the current folder)",
                "ブックマークはありません（Insert でいまのフォルダを加えます）",
            )
        } else {
            pick("No matches", "一致するものはありません")
        };
        list_widget = List::new(vec![ListItem::new(text)]).block(pane_block(
            pick("Bookmarks", "ブックマーク").to_owned(),
            true,
        ));
    }
    let mut state = ListState::default().with_selected((!empty).then_some(selected - top));
    frame.render_stateful_widget(list_widget, area, &mut state);
}

/// List of recent files, most recently viewed first: the name, then the folder dimmed.
/// Files that were not there when the list was opened are dimmed and marked "(not found)".
fn draw_recent(frame: &mut Frame, app: &App, area: Rect) {
    let colors = &config::get().colors;
    let Some(list) = &app.recent_list else {
        return;
    };
    let title = if list.filter.is_empty() {
        pick("Recent files", "最近見たファイル").to_owned()
    } else {
        tr!(
            "Recent files filter: {}",
            "最近見たファイル 絞り込み: {}",
            list.filter
        )
    };
    let block = pane_block(title, true);
    let height = (block.inner(area).height as usize).max(1);
    let matches = list.matches();
    if matches.is_empty() {
        let text = if list.items.is_empty() {
            tr!(
                "No recent files (listed after {} seconds)",
                "まだありません（{} 秒以上見ると載ります）",
                config::get().recent_seconds
            )
        } else {
            pick("No matches", "一致するものはありません").to_owned()
        };
        frame.render_widget(List::new(vec![ListItem::new(text)]).block(block), area);
        return;
    }
    let selected = list.selected.min(matches.len() - 1);
    let top = (selected + 1).saturating_sub(height);
    let dim = Style::default().fg(Color::DarkGray);
    let items: Vec<ListItem> = matches
        .iter()
        .skip(top)
        .take(height)
        .map(|f| {
            let name = width::sanitize(&f.name(), 1);
            let mut spans = Vec::new();
            if f.missing {
                spans.push(Span::styled(name, dim));
                spans.push(Span::styled(pick("(not found)", "（見つかりません）"), dim));
            } else {
                spans.push(Span::raw(name));
            }
            spans.push(Span::styled(
                format!("  {}", width::sanitize(&f.folder(), 1)),
                dim,
            ));
            ListItem::new(Line::from(spans))
        })
        .collect();
    let widget = List::new(items)
        .block(block)
        .highlight_style(selection_style(colors));
    let mut state = ListState::default().with_selected(Some(selected - top));
    frame.render_stateful_widget(widget, area, &mut state);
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

    // Some terminals draw images over text, so do not draw them while the help is laid over
    let images = app.help.is_none();

    // An image file is drawn once over the whole preview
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
            None => frame.render_widget(
                Paragraph::new(pick(
                    "Could not show the image",
                    "画像を表示できませんでした",
                )),
                inner,
            ),
        }
        return;
    }

    // Prepare drawing data for each visible image, and clear the text of the lines where it can be drawn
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
    // Source code colors are decided only for visible lines (parts not yet read in the background stay uncolored)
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
                // Horizontal scrolling is cut by our own code so columns do not shift even in the middle of a full-width character
                width::skip_columns(highlight(l, &app.search.query, colors), app.preview_hscroll)
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines).block(block), area);

    for slot in drawn {
        let size = Size::new(inner.width, slot.rows as u16);
        if let Some(p) = app.images.protocol(slot.image, size) {
            // Images sticking out above are drawn from a negative position, so only the visible part shows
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
                // Skip the continuation cell after a full-width character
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
        // Tabs align to column 8 in display width
        assert!(screen.contains("│品名    単価|"));

        // Even when shown from the middle of a full-width character, the columns of later characters do not shift
        app.preview_hscroll = 3;
        let screen = render(&mut app, 30, 6);
        println!("{screen}");
        let lines: Vec<&str> = screen.lines().collect();
        assert!(lines[1].starts_with("│ 語の文章|"), "{}", lines[1]);
        assert!(lines[2].starts_with("│     単価|"), "{}", lines[2]);
        assert!(lines[3].starts_with("│defghijkl|"), "{}", lines[3]);
        // "|" is in the same column on every line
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

        // The result list can be shown in the single-pane layout too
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
        // Select line 5 of b.txt (row 306, with two headings in between)
        app.on_key(Key::Down, 8);
        for _ in 0..303 {
            app.on_key(Key::Down, 8);
        }
        assert_eq!(app.grep.selected, 304);
        let screen = render(&mut app, 70, 10);
        println!("{screen}");
        let lines: Vec<&str> = screen.lines().collect();
        // The selected row is at the bottom of the list, with the heading and earlier rows visible above it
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
    fn renders_recent_files_with_folders() {
        let dir = crate::tempdir::create("wviewer-test").unwrap();
        let dir = dir.canonicalize().unwrap();
        for name in ["a.txt", "資料\u{202e}.txt", "gone.txt"] {
            std::fs::write(dir.join(name), "x\n").unwrap();
        }
        let mut app = App::new(&dir).unwrap();
        app.dual = false;
        app.on_key(Key::Recent, 8);
        let screen = render(&mut app, 100, 8);
        assert!(screen.contains("10 秒以上見ると載ります"), "{screen}");

        app.recent = crate::recent::Recent::at(None, Some(std::time::Duration::ZERO));
        for name in ["a.txt", "資料\u{202e}.txt", "gone.txt"] {
            app.recent.watch(Some(&dir.join(name)));
            app.recent.note();
        }
        std::fs::remove_file(dir.join("gone.txt")).unwrap();
        app.on_key(Key::Recent, 8);
        let screen = render(&mut app, 100, 8);
        let rows: Vec<&str> = screen.lines().collect();
        assert!(rows[1].contains("gone.txt（見つかりません）"), "{screen}");
        assert!(rows[2].contains("資料"), "{screen}");
        assert!(!screen.contains('\u{202e}'), "{screen}");
        assert!(rows[3].contains("a.txt") && rows[3].contains("wviewer-test"));
        assert!(screen.contains("Enter:開く"), "{screen}");
        std::fs::remove_dir_all(&dir).unwrap();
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
            // Drawn uncolored until the background parse catches up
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
        // Where a search matches, the search color wins
        app.search.query = "文字".into();
        assert_eq!(fg_at(&mut app, 3, "文"), (colors.match_fg, colors.match_bg));

        assert!(
            app.status_text().starts_with("Python"),
            "{}",
            app.status_text()
        );

        // Plain prose is not colored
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

        // Image file: drawn over the whole preview, without the "[image]" text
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

        // Image in Word: drawn once scrolled to its position
        let mut app = App::new(&fixtures.join("sample.docx")).unwrap();
        app.images
            .set_picker(ratatui_image::picker::Picker::halfblocks());
        let line = app.image_slots[0].line;
        app.preview_scroll = line - 2;
        let screen = render(&mut app, 40, 14);
        println!("{screen}");
        assert!(screen.contains('▀') || screen.contains('▄'));
        assert!(!screen.contains("[画像]"));

        // Images are not drawn while the help is laid over
        app.on_key(Key::Help, 12);
        let screen = render(&mut app, 40, 14);
        assert!(!screen.contains('▀') && !screen.contains('▄'), "{screen}");
        app.on_help_key(Key::Help, 12);

        // No crash when scrolled partway through an image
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

        // On a small screen it can scroll, and does not go past the end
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

        // No other actions while the help is open. q only closes the help
        app.on_help_key(Key::ToggleLayout, 10);
        assert!(app.help.is_some());
        app.on_help_key(Key::Quit, 10);
        assert!(app.help.is_none());
        assert!(!app.quit);
    }
}
