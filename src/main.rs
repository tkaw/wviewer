#[macro_use]
mod lang;
mod app;
mod bookmarks;
mod config;
#[cfg(all(target_os = "linux", feature = "gui"))]
mod desktop;
mod document;
mod grep;
#[cfg(feature = "gui")]
mod gui;
mod help;
mod images;
mod loader;
mod loading;
mod positions;
mod preview_cache;
mod private;
mod recent;
mod sanitize;
mod syntax;
mod tempdir;
mod ui;
mod width;

use std::io::Write;
use std::path::PathBuf;

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

use app::{App, BookmarkInput, SearchInput};

fn main() -> std::io::Result<()> {
    // The config file can fix the language, and its warnings are written in that language
    lang::apply(lang::Setting::Auto);
    let (mut cfg, mut warnings) = config::load();
    if lang::apply(cfg.language) {
        (cfg, warnings) = config::load();
    }
    let arg = std::env::args_os().nth(1);
    match arg.as_deref().and_then(|a| a.to_str()) {
        Some("-h" | "--help") => {
            if lang::is_ja() {
                println!("使い方: wviewer [ディレクトリ または ファイル]");
                println!(
                    "        wviewer --gui [ディレクトリ または ファイル]   （ウィンドウで開く）"
                );
                println!("        wviewer --dump ファイル   （表示内容を標準出力に書き出す）");
                println!(
                    "        wviewer --grep 語 [ディレクトリ]   （中身を横断して検索し、一致した行を書き出す）"
                );
                println!("        wviewer --print-config   （既定の設定ファイルを書き出す）");
                #[cfg(all(target_os = "linux", feature = "gui"))]
                println!(
                    "        wviewer --install-desktop   （アイコンとアプリを Linux のデスクトップに登録する）"
                );
            } else {
                println!("Usage: wviewer [DIRECTORY or FILE]");
                println!("       wviewer --gui [DIRECTORY or FILE]   (open in a window)");
                println!(
                    "       wviewer --dump FILE   (print what would be shown to standard output)"
                );
                println!(
                    "       wviewer --grep TERM [DIRECTORY]   (search the contents of all files and print matching lines)"
                );
                println!("       wviewer --print-config   (print the default config file)");
                #[cfg(all(target_os = "linux", feature = "gui"))]
                println!(
                    "       wviewer --install-desktop   (register the icon and app with the Linux desktop)"
                );
            }
            println!("{}wviewer --version", lang::pick("       ", "        "));
            println!();
            match config::path() {
                Some(p) => println!(
                    "{} {}",
                    lang::pick("Config file:", "設定ファイル:"),
                    p.display()
                ),
                None => println!(
                    "{}",
                    lang::pick(
                        "Config file: (location cannot be determined)",
                        "設定ファイル: （場所を決められません）"
                    )
                ),
            }
            if let Some(p) = bookmarks::file_path() {
                println!(
                    "{} {}",
                    lang::pick("Bookmarks:", "ブックマーク:"),
                    p.display()
                );
            }
            if let Some(p) = recent::file_path() {
                println!(
                    "{} {}",
                    lang::pick("Recent files:", "最近見たファイル:"),
                    p.display()
                );
            }
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("wviewer {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        #[cfg(all(target_os = "linux", feature = "gui"))]
        Some("--install-desktop") => return desktop::install(),
        Some("--print-config") => {
            print!("{}", config::DEFAULT_CONFIG);
            return Ok(());
        }
        _ => {}
    }
    config::install(cfg);
    if arg.as_deref().and_then(|a| a.to_str()) == Some("--dump") {
        for w in &warnings {
            eprintln!("{w}");
        }
        return dump(std::env::args_os().nth(2));
    }
    if matches!(
        arg.as_deref().and_then(|a| a.to_str()),
        Some("--gui" | "-g")
    ) {
        let start = std::env::args_os()
            .nth(2)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        return gui_main(start, &warnings);
    }
    if arg.as_deref().and_then(|a| a.to_str()) == Some("--grep") {
        return grep_cli(std::env::args_os().nth(2), std::env::args_os().nth(3));
    }
    let start = arg.map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let mut app = App::new(&start)?;
    if !warnings.is_empty() {
        app.message = warnings.join(" / ");
    }

    let mut terminal = ratatui::init();
    let image_mode = match images::protocol_from_env() {
        Some(forced) => config::ImageMode::Force(forced),
        None => config::get().image,
    };
    if image_mode != config::ImageMode::Off {
        // Ask the terminal which image protocol it supports. If unknown, draw with character blocks
        let mut picker = ratatui_image::picker::Picker::from_query_stdio()
            .unwrap_or_else(|_| ratatui_image::picker::Picker::halfblocks());
        if let config::ImageMode::Force(forced) = image_mode {
            picker.set_protocol_type(forced);
        }
        app.images.set_picker(picker);
    }
    let result = run(&mut terminal, &mut app);
    app.on_exit();
    ratatui::restore();
    result
}

#[cfg(feature = "gui")]
fn gui_main(start: PathBuf, warnings: &[String]) -> std::io::Result<()> {
    for w in warnings {
        eprintln!("{w}");
    }
    if !start.exists() {
        eprintln!(
            "{}",
            tr!("{} not found", "{} が見つかりません", start.display())
        );
        std::process::exit(2);
    }
    if let Err(e) = gui::run(start, warnings) {
        eprintln!("{e}");
        std::process::exit(1);
    }
    Ok(())
}

#[cfg(not(feature = "gui"))]
fn gui_main(_start: PathBuf, _warnings: &[String]) -> std::io::Result<()> {
    eprintln!(
        "{}",
        lang::pick(
            "This wviewer was built without the GUI (build it with cargo build --features gui)",
            "この wviewer は GUI 版を含めずにビルドされています（cargo build --features gui で作れます）"
        )
    );
    std::process::exit(2);
}

/// Write the display contents to standard output as they are, without opening the TUI.
fn dump(path: Option<std::ffi::OsString>) -> std::io::Result<()> {
    let Some(path) = path else {
        eprintln!(
            "{}",
            lang::pick(
                "--dump needs a file",
                "--dump にはファイルを指定してください"
            )
        );
        std::process::exit(2);
    };
    match loader::load(std::path::Path::new(&path)) {
        Ok((_, doc)) => {
            let rendered = doc.into_rendered();
            for (i, line) in rendered.lines.iter().enumerate() {
                // For lines left free for an image, print only the first "[image]"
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

/// Search across files without opening the TUI and print "path:line: matching line".
/// Line numbers are the preview's line numbers (from 1).
fn grep_cli(
    query: Option<std::ffi::OsString>,
    dir: Option<std::ffi::OsString>,
) -> std::io::Result<()> {
    let Some(query) = query
        .and_then(|q| q.into_string().ok())
        .filter(|q| !q.is_empty())
    else {
        eprintln!(
            "{}",
            lang::pick(
                "--grep needs a search term",
                "--grep には検索語を指定してください"
            )
        );
        std::process::exit(2);
    };
    let root = dir.map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let mut g = grep::Grep::default();
    g.start(root, query);
    let mut printed = 0;
    let mut out = std::io::stdout().lock();
    loop {
        let searching = g.searching();
        g.poll(std::time::Duration::from_millis(100));
        for hit in &g.hits[printed..] {
            let line = format!(
                "{}:{}: {}",
                g.display_path(hit.file),
                hit.line + 1,
                hit.text
            );
            // If the output is closed (by head and so on), end quietly
            if writeln!(out, "{line}").is_err() {
                return Ok(());
            }
        }
        out.flush()?;
        printed = g.hits.len();
        if !searching {
            break;
        }
    }
    if g.truncated {
        eprintln!(
            "{}",
            tr!(
                "Stopped after more than {} matches",
                "一致が {} 件を超えたので打ち切りました",
                grep::MAX_HITS
            )
        );
    }
    if printed == 0 {
        std::process::exit(1);
    }
    Ok(())
}

/// Interval for checking results while loading.
const LOADING_POLL: std::time::Duration = std::time::Duration::from_millis(30);

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    let mut dirty = true;
    while !app.quit {
        if app.poll_loading() {
            dirty = true;
        }
        // While keys are queued, handle them before drawing (when a key is held down,
        // intermediate screens are not drawn and files on the way are not read)
        if dirty && !event::poll(std::time::Duration::ZERO)? {
            terminal.draw(|f| ui::draw(f, &mut *app))?;
            dirty = false;
        }
        // While loading, wait for key input and redraw when results arrive. Draw nothing if nothing happens
        if app.busy() && !event::poll(LOADING_POLL)? {
            continue;
        }
        // Wake up once when the file shown becomes due for the recent files
        if let Some(wait) = app.recent_wait()
            && !event::poll(wait.max(LOADING_POLL))?
        {
            continue;
        }
        let ev = event::read()?;
        dirty = true;
        if let Event::Key(key) = ev {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            app.input_pending = event::poll(std::time::Duration::ZERO)?;
            let height = ui::preview_height(terminal.get_frame().area());
            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                app.quit = true;
            } else if app.help.is_some() {
                // Esc can close the help even if bindings are changed
                if key.code == KeyCode::Esc {
                    app.help = None;
                } else if let Some(k) = config::get().keys.lookup(key.code, key.modifiers) {
                    app.on_help_key(k, height);
                }
            } else if app.search.input.is_some() {
                if let Some(input) = map_search_input(key.code) {
                    app.on_search_input(input, height);
                }
            } else if app.grep.input.is_some() {
                if let Some(input) = map_search_input(key.code) {
                    app.on_grep_input(input, height);
                }
            } else if app.bookmark_name.is_some() {
                if let Some(input) = map_search_input(key.code) {
                    app.on_bookmark_name_input(input);
                }
            } else if app.bookmark_list.is_some() {
                if let Some(input) = map_bookmark_input(key.code, key.modifiers) {
                    app.on_bookmark_input(input, height);
                }
            } else if app.recent_list.is_some() {
                if let Some(input) = map_bookmark_input(key.code, key.modifiers) {
                    app.on_recent_input(input, height);
                }
            } else if let Some(k) = config::get().keys.lookup(key.code, key.modifiers) {
                app.on_key(k, height);
            }
            app.input_pending = false;
        }
    }
    Ok(())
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

/// Keys while the bookmark list (same as wfiler) or the list of recent files is open.
fn map_bookmark_input(code: KeyCode, mods: KeyModifiers) -> Option<BookmarkInput> {
    let moving = mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    Some(match code {
        KeyCode::Up if moving => BookmarkInput::MoveUp,
        KeyCode::Down if moving => BookmarkInput::MoveDown,
        KeyCode::Up => BookmarkInput::Up,
        KeyCode::Down => BookmarkInput::Down,
        KeyCode::PageUp => BookmarkInput::PageUp,
        KeyCode::PageDown => BookmarkInput::PageDown,
        KeyCode::Home => BookmarkInput::Top,
        KeyCode::End => BookmarkInput::Bottom,
        KeyCode::Enter => BookmarkInput::Go,
        KeyCode::Delete => BookmarkInput::Remove,
        KeyCode::Insert => BookmarkInput::Add,
        KeyCode::F(2) => BookmarkInput::Rename,
        KeyCode::Esc => BookmarkInput::Close,
        KeyCode::Backspace => BookmarkInput::Backspace,
        KeyCode::Char(c) if !moving => BookmarkInput::Char(c),
        _ => return None,
    })
}
