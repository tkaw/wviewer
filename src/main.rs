mod app;
mod config;
mod document;
mod images;
mod loader;
mod loading;
mod ui;
mod width;

use std::path::PathBuf;

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

use app::{App, SearchInput};

fn main() -> std::io::Result<()> {
    let arg = std::env::args_os().nth(1);
    match arg.as_deref().and_then(|a| a.to_str()) {
        Some("-h" | "--help") => {
            println!("使い方: wviewer [ディレクトリ または ファイル]");
            println!("        wviewer --dump ファイル   （表示内容を標準出力に書き出す）");
            println!("        wviewer --print-config   （既定の設定ファイルを書き出す）");
            println!("        wviewer --version");
            println!();
            match config::path() {
                Some(p) => println!("設定ファイル: {}", p.display()),
                None => println!("設定ファイル: （場所を決められません）"),
            }
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("wviewer {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--print-config") => {
            print!("{}", config::DEFAULT_CONFIG);
            return Ok(());
        }
        _ => {}
    }
    let (cfg, warnings) = config::load();
    config::install(cfg);
    if arg.as_deref().and_then(|a| a.to_str()) == Some("--dump") {
        for w in &warnings {
            eprintln!("{w}");
        }
        return dump(std::env::args_os().nth(2));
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
        // 端末が対応する画像表示方式を問い合わせる。分からなければ文字ブロックで描く
        let mut picker = ratatui_image::picker::Picker::from_query_stdio()
            .unwrap_or_else(|_| ratatui_image::picker::Picker::halfblocks());
        if let config::ImageMode::Force(forced) = image_mode {
            picker.set_protocol_type(forced);
        }
        app.images.set_picker(picker);
    }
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

/// 読み込み中に結果を確かめる間隔。
const LOADING_POLL: std::time::Duration = std::time::Duration::from_millis(30);

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    while !app.quit {
        app.poll_loading();
        terminal.draw(|f| ui::draw(f, &mut *app))?;
        // 読み込み中はキー入力を待ちながら、結果が届いたら描き直す
        if app.loading.is_some() && !event::poll(LOADING_POLL)? {
            continue;
        }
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
            } else if let Some(k) = config::get().keys.lookup(key.code, key.modifiers) {
                app.on_key(k, height);
            }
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
