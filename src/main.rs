mod app;
mod document;
mod loader;
mod ui;

use std::path::PathBuf;

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

use app::{App, Key, SearchInput};

fn main() -> std::io::Result<()> {
    let arg = std::env::args_os().nth(1);
    if matches!(
        arg.as_deref().and_then(|a| a.to_str()),
        Some("-h" | "--help")
    ) {
        println!("使い方: wviewer [ディレクトリ または ファイル]");
        return Ok(());
    }
    let start = arg.map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let mut app = App::new(&start)?;

    let mut terminal = ratatui::init();
    let result = run(&mut terminal, &mut app);
    ratatui::restore();
    result
}

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    while !app.quit {
        terminal.draw(|f| ui::draw(f, app))?;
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
