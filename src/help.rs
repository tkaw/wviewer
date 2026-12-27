//! List shown on the key help screen (`?` / F1).
//!
//! Both the terminal and GUI versions show the keys as changed in [keys] of the config file.
//! GUI-only actions (wrapping, PDF zoom and so on) show their fixed keys.

use crate::app::Key;
use crate::config::KeyMap;
use crate::lang::pick;

/// One help line: the key text and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub keys: String,
    pub text: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub entries: Vec<Entry>,
}

/// Terminal version actions. Every action with a name in the config file appears here exactly once.
fn tui_groups() -> Vec<(&'static str, Vec<(Key, &'static str)>)> {
    vec![
        (
            pick("Move", "移動"),
            vec![
                (
                    Key::Up,
                    pick(
                        "Up (list selection, preview scrolling)",
                        "上へ（一覧の選択、プレビューのスクロール）",
                    ),
                ),
                (Key::Down, pick("Down", "下へ")),
                (Key::PageUp, pick("Up one screen", "1画面上へ")),
                (Key::PageDown, pick("Down one screen", "1画面下へ")),
                (Key::Top, pick("To the top", "先頭へ")),
                (Key::Bottom, pick("To the end", "末尾へ")),
                (
                    Key::Enter,
                    pick(
                        "Enter a folder / open a file",
                        "フォルダに入る / ファイルを開く",
                    ),
                ),
                (
                    Key::Back,
                    pick(
                        "To the parent folder / back to the list",
                        "親フォルダへ / 一覧に戻る",
                    ),
                ),
                (
                    Key::SwitchFocus,
                    pick(
                        "Switch between the left and right panes",
                        "左右の画面を切り替える",
                    ),
                ),
                (
                    Key::ToggleLayout,
                    pick("One pane / two panes", "1画面 / 2画面"),
                ),
            ],
        ),
        (
            pick("Search", "検索"),
            vec![
                (
                    Key::SearchStart,
                    pick(
                        "Search in the document (Enter to confirm, Esc to cancel)",
                        "文書の中を検索（Enter で決定、Esc でやめる）",
                    ),
                ),
                (Key::SearchNext, pick("Next match", "次の一致")),
                (Key::SearchPrev, pick("Previous match", "前の一致")),
                (
                    Key::Grep,
                    pick(
                        "Search all files under the folder",
                        "フォルダ以下の全ファイルを検索",
                    ),
                ),
            ],
        ),
        (
            pick("View", "表示"),
            vec![
                (
                    Key::NextPage,
                    pick(
                        "Next page (sheet, slide, chapter)",
                        "次のページ（シート、スライド、章）",
                    ),
                ),
                (Key::PrevPage, pick("Previous page", "前のページ")),
                (Key::ScrollRight, pick("Scroll right", "右へスクロール")),
                (Key::ScrollLeft, pick("Scroll left", "左へスクロール")),
                (
                    Key::CycleImageProtocol,
                    pick(
                        "Switch the image display method",
                        "画像の表示方式を切り替える",
                    ),
                ),
                (
                    Key::RotateRight,
                    pick(
                        "Rotate the image 90° clockwise",
                        "画像を時計回りに 90° 回す",
                    ),
                ),
                (
                    Key::RotateLeft,
                    pick(
                        "Rotate the image 90° counterclockwise",
                        "画像を反時計回りに 90° 回す",
                    ),
                ),
            ],
        ),
        (
            pick("Recent files", "最近見たファイル"),
            vec![(
                Key::Recent,
                pick("List of recently viewed files", "最近見たファイルの一覧"),
            )],
        ),
        (
            pick("Bookmarks", "ブックマーク"),
            vec![
                (
                    Key::Bookmarks,
                    pick("List of folder bookmarks", "フォルダのブックマークの一覧"),
                ),
                (
                    Key::AddBookmark,
                    pick(
                        "Bookmark the current folder",
                        "いまのフォルダをブックマークに加える",
                    ),
                ),
                // Bookmarks 1-9 share one line (GoBookmark(2..=9) also shows on this line)
                (
                    Key::GoBookmark(1),
                    pick("Go to bookmark 1-9", "1〜9 番目のブックマークへ移る"),
                ),
            ],
        ),
        (
            pick("Other", "その他"),
            vec![
                (
                    Key::Help,
                    pick("Open / close this help", "このヘルプを開く / 閉じる"),
                ),
                (Key::Quit, pick("Quit", "終了")),
            ],
        ),
    ]
}

/// Keys that work only inside the bookmark list (fixed, cannot be changed). Same in the terminal and GUI versions.
fn bookmark_list_entries(move_keys: &str) -> Vec<Entry> {
    vec![
        fixed(
            pick("(characters)", "（文字）"),
            pick(
                "In the list: filter by name or path (Enter goes there)",
                "一覧の中: 名前やパスで絞り込む（Enter でそこへ移る）",
            ),
        ),
        fixed(
            "Insert",
            pick(
                "In the list: add the current folder",
                "一覧の中: いまのフォルダを加える",
            ),
        ),
        fixed("F2", pick("In the list: rename", "一覧の中: 名前を変える")),
        Entry {
            keys: move_keys.to_owned(),
            text: pick(
                "In the list: move up / down one (the number changes)",
                "一覧の中: 1つ上 / 下へ動かす（番号が変わる）",
            ),
        },
        fixed(
            "Delete",
            pick(
                "In the list: remove from the list (the folder stays)",
                "一覧の中: 一覧から外す（フォルダはそのまま）",
            ),
        ),
        fixed("Esc", pick("Close the list", "一覧を閉じる")),
    ]
}

/// Keys that work only inside the list of recent files (fixed, cannot be changed).
fn recent_list_entries() -> Vec<Entry> {
    vec![
        fixed(
            pick("(characters)", "（文字）"),
            pick(
                "In the list: filter by path (Enter opens the file)",
                "一覧の中: パスで絞り込む（Enter でそのファイルを開く）",
            ),
        ),
        fixed(
            "Delete",
            pick(
                "In the list: remove from the list (the file stays)",
                "一覧の中: 一覧から外す（ファイルはそのまま）",
            ),
        ),
        fixed("Esc", pick("Close the list", "一覧を閉じる")),
    ]
}

/// Keys that go to bookmarks 1-9. Shown together as "1-9" when left at the defaults.
pub fn go_bookmark_keys(keys: &KeyMap) -> String {
    let per: Vec<Vec<String>> = (1..=9).map(|n| keys.labels(Key::GoBookmark(n))).collect();
    let default = per
        .iter()
        .enumerate()
        .all(|(i, l)| l.len() == 1 && l[0] == (i + 1).to_string());
    if default {
        return pick("1-9", "1〜9").to_owned();
    }
    let all: Vec<String> = per.into_iter().flatten().collect();
    if all.is_empty() {
        none().to_owned()
    } else {
        all.join(" ")
    }
}

/// Help for the terminal version. `keys` is the key binding in use.
pub fn tui(keys: &KeyMap) -> Vec<Section> {
    let mut sections: Vec<Section> = tui_groups()
        .into_iter()
        .map(|(title, items)| Section {
            title,
            entries: items
                .into_iter()
                .map(|(action, text)| Entry {
                    keys: match action {
                        Key::GoBookmark(_) => go_bookmark_keys(keys),
                        _ => keys_text(keys, action),
                    },
                    text,
                })
                .collect(),
        })
        .collect();
    if let Some(recent) = sections
        .iter_mut()
        .find(|s| s.title == pick("Recent files", "最近見たファイル"))
    {
        recent.entries.extend(recent_list_entries());
    }
    if let Some(bm) = sections
        .iter_mut()
        .find(|s| s.title == pick("Bookmarks", "ブックマーク"))
    {
        bm.entries.extend(bookmark_list_entries("C-Up C-Down"));
    }
    if let Some(other) = sections.last_mut() {
        other.entries.push(fixed(
            "C-c",
            pick("Quit (cannot be changed)", "終了（変えられません）"),
        ));
    }
    sections
}

/// Help for the GUI version. Actions named in the config file show their [keys] keys, and GUI-only actions are added.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn gui(keys: &KeyMap) -> Vec<Section> {
    let k = |action| keys_text(keys, action);
    let cmd = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    };
    let c = |k: &str| format!("{cmd}{k}");
    let e = |keys: String, text| Entry { keys, text };
    // In the GUI Esc means "cancel / close", so it is not used to quit
    let quit: Vec<String> = keys
        .labels(Key::Quit)
        .into_iter()
        .filter(|l| l != "Esc")
        .collect();
    vec![
        Section {
            title: pick("Move", "移動"),
            entries: vec![
                e(
                    join(&[&k(Key::Up), &k(Key::Down)]),
                    pick(
                        "Body: up / down one line. List: move the selection and open",
                        "本文: 1行上 / 下へ。一覧: 選択を動かして開く",
                    ),
                ),
                e(k(Key::PageDown), pick("Down one screen", "1画面下へ")),
                e(
                    join(&[&k(Key::PageUp), "Shift+Space"]),
                    pick("Up one screen", "1画面上へ"),
                ),
                e(
                    join(&[&k(Key::Top), "/", &k(Key::Bottom)]),
                    pick("To the top / to the end", "先頭へ / 末尾へ"),
                ),
                e(
                    k(Key::Enter),
                    pick(
                        "Enter a folder / open a file and go to the body",
                        "フォルダに入る / ファイルを開いて本文へ",
                    ),
                ),
                e(
                    k(Key::Back),
                    pick(
                        "From the body to the list / from search results to the file list / to the parent folder",
                        "本文から一覧へ / 検索結果からファイル一覧へ / 親フォルダへ",
                    ),
                ),
                e(
                    k(Key::SwitchFocus),
                    pick(
                        "Switch between list and body (click works too; a frame marks where keys go)",
                        "一覧 / 本文を切り替える（クリックでも。キーの効く側に枠）",
                    ),
                ),
                e(
                    k(Key::ToggleLayout),
                    pick("Hide / show the list on the left", "左の一覧を隠す / 出す"),
                ),
            ],
        },
        Section {
            title: pick("Search", "検索"),
            entries: vec![
                e(
                    join(&[&k(Key::SearchStart), &c("F")]),
                    pick(
                        "Search in the document (Enter: next, Shift+Enter: previous)",
                        "文書の中を検索（Enter で次、Shift+Enter で前）",
                    ),
                ),
                e(
                    join(&[&k(Key::SearchNext), "F3"]),
                    pick("Next match", "次の一致"),
                ),
                e(
                    join(&[&k(Key::SearchPrev), "Shift+F3"]),
                    pick("Previous match", "前の一致"),
                ),
                e(
                    join(&[&k(Key::Grep), &c("Shift+F")]),
                    pick(
                        "Search all files under the folder",
                        "フォルダ以下の全ファイルを検索",
                    ),
                ),
                fixed(
                    "Esc",
                    pick(
                        "Cancel the search / close the search results",
                        "検索をやめる / 検索結果を閉じる",
                    ),
                ),
            ],
        },
        Section {
            title: pick("View", "表示"),
            entries: vec![
                e(
                    join(&[&k(Key::NextPage), &k(Key::PrevPage)]),
                    pick(
                        "Next / previous page (sheet, slide, chapter)",
                        "次 / 前のページ（シート、スライド、章）",
                    ),
                ),
                fixed(
                    "W",
                    pick(
                        "Wrap long lines / do not wrap",
                        "長い行を折り返す / 折り返さない",
                    ),
                ),
                e(
                    join(&[&k(Key::ScrollRight), &k(Key::ScrollLeft)]),
                    pick(
                        "Scroll right / left (wide tables; Shift+wheel works too)",
                        "右へ / 左へスクロール（幅の広い表。Shift+ホイールでも）",
                    ),
                ),
                fixed(
                    "P",
                    pick(
                        "PDF page view and rendered HTML / text only",
                        "PDF のページ表示・HTML の見た目の表示 / 文字だけの表示",
                    ),
                ),
                fixed(
                    "D",
                    pick(
                        "PDF pages: two side by side / one",
                        "PDF のページ: 見開き（2ページを左右に並べる）/ 1ページずつ",
                    ),
                ),
                fixed(
                    "X",
                    pick(
                        "Two pages: swap left and right (vertical Japanese, manga)",
                        "見開き: 左右を入れ替える（縦書きの本や漫画など）",
                    ),
                ),
                fixed(
                    "C",
                    pick(
                        "Two pages: first page alone as a cover / paired with the second",
                        "見開き: 先頭ページを表紙として単独で出す / 2ページ目と並べる",
                    ),
                ),
                fixed(
                    "+ - 0",
                    pick(
                        "Zoom in / zoom out / normal size (text, HTML, EPUB; PDF pages: 0 fits the window)",
                        "拡大 / 縮小 / 元の大きさ（文字・HTML・EPUB。PDF のページでは 0 でウィンドウに合わせる）",
                    ),
                ),
                fixed(
                    "{ }",
                    pick(
                        "Darken / brighten the window (for long reading; click the % to go back to 100%)",
                        "ウィンドウを暗く / 明るく（長く読む時に。% を押すと 100% に戻る）",
                    ),
                ),
                e(
                    join(&[&c("+"), &c("-")]),
                    pick(
                        "Make the whole window (lists and buttons too) larger / smaller",
                        "ウィンドウ全体（一覧やボタンも）を大きく / 小さく",
                    ),
                ),
                e(
                    k(Key::RotateRight),
                    pick(
                        "Rotate images 90° clockwise (documents with images)",
                        "画像を時計回りに 90° 回す（画像のある文書）",
                    ),
                ),
                e(
                    k(Key::RotateLeft),
                    pick(
                        "Rotate images 90° counterclockwise (documents with images)",
                        "画像を反時計回りに 90° 回す（画像のある文書）",
                    ),
                ),
            ],
        },
        Section {
            title: pick("Recent files", "最近見たファイル"),
            entries: std::iter::once(e(
                k(Key::Recent),
                pick(
                    "List of recently viewed files (the \"Recent\" tab on the left)",
                    "最近見たファイルの一覧（左の「最近」タブ）",
                ),
            ))
            .chain(recent_list_entries())
            .collect(),
        },
        Section {
            title: pick("Bookmarks", "ブックマーク"),
            entries: [
                e(
                    k(Key::Bookmarks),
                    pick(
                        "List of folder bookmarks (the \"Bookmarks\" tab on the left)",
                        "フォルダのブックマークの一覧（左の「ブックマーク」タブ）",
                    ),
                ),
                e(
                    k(Key::AddBookmark),
                    pick(
                        "Bookmark the current folder",
                        "いまのフォルダをブックマークに加える",
                    ),
                ),
                e(
                    go_bookmark_keys(keys),
                    pick("Go to bookmark 1-9", "1〜9 番目のブックマークへ移る"),
                ),
            ]
            .into_iter()
            .chain(bookmark_list_entries(&join(&[&c("↑"), &c("↓")])))
            .collect(),
        },
        Section {
            title: pick("Other", "その他"),
            entries: vec![
                e(
                    join(&[&c("R"), "F5"]),
                    pick(
                        "Reload (also r in documents without images)",
                        "読み直す（画像のない文書では r でも）",
                    ),
                ),
                e(
                    join(&[&k(Key::Help), "Esc"]),
                    pick("Open / close this help", "このヘルプを開く / 閉じる"),
                ),
                e(join(&[&quit.join(" "), &c("Q")]), pick("Quit", "終了")),
            ],
        },
    ]
}

/// Keys bound to an action, separated by spaces. "(none)" if nothing is bound.
fn keys_text(keys: &KeyMap, action: Key) -> String {
    let labels = keys.labels(action);
    if labels.is_empty() {
        none().to_owned()
    } else {
        labels.join(" ")
    }
}

#[cfg_attr(not(feature = "gui"), allow(dead_code))]
fn join(parts: &[&str]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty() && **p != none())
        .copied()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Shown for an action with no key.
fn none() -> &'static str {
    pick("(none)", "（なし）")
}

fn fixed(keys: &str, text: &'static str) -> Entry {
    Entry {
        keys: keys.to_owned(),
        text,
    }
}

/// Lay the help out in lines (for terminal drawing and tests). The key column is padded to `key_width` columns.
pub fn lines(sections: &[Section]) -> Vec<String> {
    let key_width = sections
        .iter()
        .flat_map(|s| &s.entries)
        .map(|e| crate::width::width(&e.keys))
        .max()
        .unwrap_or(0);
    let mut out = Vec::new();
    for (i, s) in sections.iter().enumerate() {
        if i > 0 {
            out.push(String::new());
        }
        out.push(s.title.to_owned());
        for e in &s.entries {
            let pad = key_width - crate::width::width(&e.keys);
            out.push(format!("  {}{}  {}", e.keys, " ".repeat(pad), e.text));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ACTIONS, parse};

    #[test]
    fn every_configurable_action_is_listed_once() {
        for (name, action) in ACTIONS {
            // Bookmarks 2-9 are shown on the line of bookmark 1
            let action = match action {
                Key::GoBookmark(_) => &Key::GoBookmark(1),
                a => a,
            };
            let n = tui_groups()
                .iter()
                .flat_map(|(_, items)| items.iter())
                .filter(|(a, _)| a == action)
                .count();
            assert_eq!(n, 1, "{name}");
        }
    }

    /// Whether `s` has Japanese characters (kana, kanji, full-width punctuation).
    fn has_japanese(s: &str) -> bool {
        s.chars().any(|c| {
            matches!(c, '\u{3000}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}' | '\u{ff01}'..='\u{ff5e}')
        })
    }

    #[test]
    fn english_help_has_no_japanese() {
        use crate::lang::{Lang, with};
        let keys = KeyMap::default();
        let (tui_lines, gui_lines) = with(Lang::En, || (lines(&tui(&keys)), lines(&gui(&keys))));
        assert_eq!(tui_lines[0], "Move");
        for line in tui_lines.iter().chain(&gui_lines) {
            assert!(!has_japanese(line), "{line}");
        }
        let ja = with(Lang::Ja, || lines(&tui(&keys)));
        assert_eq!(ja[0], "移動");
        assert_eq!(ja.len(), tui_lines.len());
    }

    #[test]
    fn tui_help_shows_the_configured_keys() {
        let text = lines(&tui(&KeyMap::default())).join("\n");
        assert!(text.contains("j Down"), "{text}");
        assert!(text.contains("? F1"), "{text}");
        assert!(text.contains("1〜9"), "{text}");
        assert!(text.contains("  B "), "{text}");

        let (config, warnings) = parse("[keys]\ndown = [\"C-n\"]\nhelp = \"h\"\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        let text = lines(&tui(&config.keys)).join("\n");
        assert!(text.contains("C-n"), "{text}");
        assert!(!text.contains("j Down"), "{text}");
        // h moved to help, so it is no longer a back key
        assert!(text.contains("Backspace Left"), "{text}");
        assert!(text.contains("  h "), "{text}");
    }

    #[test]
    fn remapped_bookmark_numbers_are_listed() {
        let (config, _) = parse("[keys]\nbookmark_1 = \"A-1\"\nbookmark_2 = []\n");
        assert_eq!(go_bookmark_keys(&config.keys), "A-1 3 4 5 6 7 8 9");
    }

    #[test]
    fn unbound_action_says_none() {
        let (config, _) = parse("[keys]\ngrep = []\n");
        let text = lines(&tui(&config.keys)).join("\n");
        assert!(text.contains("（なし）"), "{text}");
    }

    #[test]
    fn gui_help_follows_the_configured_keys() {
        let text = lines(&gui(&KeyMap::default())).join("\n");
        assert!(text.contains("k Up j Down"), "{text}");
        assert!(text.contains("  Tab "), "{text}");
        assert!(text.contains("> L < H"), "{text}");
        // Esc does not quit in the GUI
        assert!(
            text.contains("  q Ctrl+Q") || text.contains("  q ⌘Q"),
            "{text}"
        );

        let (config, _) = parse(
            "[keys]\nrotate_right = \"t\"\nhelp = \"F2\"\ndown = \"C-n\"\npage_up = [\"b\", \"PageUp\"]\n",
        );
        let text = lines(&gui(&config.keys)).join("\n");
        assert!(text.contains("  t "), "{text}");
        assert!(text.contains("F2 Esc"), "{text}");
        assert!(text.contains("k Up C-n"), "{text}");
        assert!(text.contains("b PgUp Shift+Space"), "{text}");
    }

    #[test]
    fn gui_help_lists_every_action_the_gui_uses() {
        let text = lines(&gui(&KeyMap::default())).join("\n");
        for (name, action) in ACTIONS {
            // The GUI has no terminal image protocol. Quit is shown without Esc
            if matches!(action, Key::CycleImageProtocol | Key::Quit) {
                continue;
            }
            let keys = match action {
                Key::GoBookmark(_) => "1〜9".to_owned(),
                a => keys_text(&KeyMap::default(), *a),
            };
            assert!(text.contains(&keys), "{name}: {keys}");
        }
    }

    #[test]
    fn key_column_is_aligned() {
        let sections = tui(&KeyMap::default());
        let l = lines(&sections);
        let entries: Vec<&Entry> = sections.iter().flat_map(|s| &s.entries).collect();
        let rows: Vec<&String> = l.iter().filter(|s| s.starts_with("  ")).collect();
        assert_eq!(rows.len(), entries.len());
        let starts: Vec<usize> = rows
            .iter()
            .zip(&entries)
            .map(|(row, e)| crate::width::width(row) - crate::width::width(e.text))
            .collect();
        assert!(starts.windows(2).all(|w| w[0] == w[1]), "{l:#?}");
    }
}
