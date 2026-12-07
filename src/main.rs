mod app;
mod document;
mod images;
mod loader;
mod ui;

use std::path::PathBuf;

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

use app::{App, Key, SearchInput};

fn main() -> std::io::Result<()> {
    let arg = std::env::args_os().nth(1);
    match arg.as_deref().and_then(|a| a.to_str()) {
        Some("-h" | "--help") => {
            println!("使い方: wviewer [ディレクトリ または ファイル]");
            println!("        wviewer --dump ファイル   （表示内容を標準出力に書き出す）");
            return Ok(());
        }
        Some("--dump") => return dump(std::env::args_os().nth(2)),
        _ => {}
    }
    let start = arg.map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let mut app = App::new(&start)?;

    let mut terminal = ratatui::init();
    // 端末が対応する画像表示方式を問い合わせる。分からなければ文字ブロックで描く
    let mut picker = ratatui_image::picker::Picker::from_query_stdio()
        .unwrap_or_else(|_| ratatui_image::picker::Picker::halfblocks());
    if let Some(forced) = images::protocol_from_env() {
        picker.set_protocol_type(forced);
    }
    app.images.set_picker(picker);
    let result = run(&mut terminal, &mut app);
    ratatui::restore();
    result
}

/// TUI を開かずに、表示内容をそのまま標準出力に書き出す。
fn dump(path: Option<std::ffi::OsString>) -> std::io::Result<()> {
    let Some(path) = path else {
        eprintln!("--dump にはファイルを指定してください");
        std::process::exit(2);
    };
    match loader::load(std::path::Path::new(&path)) {
        Ok((_, doc)) => {
            let rendered = doc.render();
            for (i, line) in rendered.lines.iter().enumerate() {
                // 画像のために空けた行は、先頭の「[画像]」だけを出す
                let in_image_gap = rendered
                    .images
                    .iter()
                    .any(|s| i > s.line && i < s.line + s.rows);
                if !in_image_gap {
                    println!("{line}");
                }
            }
            Ok(())
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    while !app.quit {
        terminal.draw(|f| ui::draw(f, &mut *app))?;
        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            let height = ui::preview_height(terminal.get_frame().area());
            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                app.quit = true;
            } else if app.search.input.is_some() {
                if let Some(input) = map_search_input(key.code) {
                    app.on_search_input(input, height);
                }
            } else if let Some(k) = map_key(key.code, key.modifiers) {
                app.on_key(k, height);
            }
        }
    }
    Ok(())
}

fn map_key(code: KeyCode, _mods: KeyModifiers) -> Option<Key> {
    Some(match code {
        KeyCode::Char('q') | KeyCode::Esc => Key::Quit,
        KeyCode::Up | KeyCode::Char('k') => Key::Up,
        KeyCode::Down | KeyCode::Char('j') => Key::Down,
        KeyCode::PageUp | KeyCode::Char('b') => Key::PageUp,
        KeyCode::PageDown | KeyCode::Char(' ') => Key::PageDown,
        KeyCode::Home | KeyCode::Char('g') => Key::Top,
        KeyCode::End | KeyCode::Char('G') => Key::Bottom,
        KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => Key::Enter,
        KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => Key::Back,
        KeyCode::Tab => Key::SwitchFocus,
        KeyCode::Char('v') => Key::ToggleLayout,
        KeyCode::Char('i') => Key::CycleImageProtocol,
        KeyCode::Char('/') => Key::SearchStart,
        KeyCode::Char('n') => Key::SearchNext,
        KeyCode::Char('N') => Key::SearchPrev,
        KeyCode::Char('>') | KeyCode::Char('L') => Key::ScrollRight,
        KeyCode::Char('<') | KeyCode::Char('H') => Key::ScrollLeft,
        KeyCode::Char(']') => Key::NextPage,
        KeyCode::Char('[') => Key::PrevPage,
        _ => return None,
    })
}

fn map_search_input(code: KeyCode) -> Option<SearchInput> {
    Some(match code {
        KeyCode::Char(c) => SearchInput::Char(c),
        KeyCode::Backspace => SearchInput::Backspace,
        KeyCode::Enter => SearchInput::Commit,
        KeyCode::Esc => SearchInput::Cancel,
        _ => return None,
    })
}
