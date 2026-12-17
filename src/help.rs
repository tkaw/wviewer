//! キー操作のヘルプ画面（`?` / F1）に出す一覧。
//!
//! 端末版も GUI 版も、設定ファイルの [keys] で変えたキーをそのまま出す。
//! GUI 版だけの操作（折り返し、PDF の拡大など）は決まったキーを出す。

use crate::app::Key;
use crate::config::KeyMap;

/// ヘルプの1行: キーの表記と、その働き。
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

/// 端末版の操作。設定ファイルで名前の付いた操作はすべてここに1回ずつ出す。
const TUI_GROUPS: &[(&str, &[(Key, &str)])] = &[
    (
        "移動",
        &[
            (Key::Up, "上へ（一覧の選択、プレビューのスクロール）"),
            (Key::Down, "下へ"),
            (Key::PageUp, "1画面上へ"),
            (Key::PageDown, "1画面下へ"),
            (Key::Top, "先頭へ"),
            (Key::Bottom, "末尾へ"),
            (Key::Enter, "フォルダに入る / ファイルを開く"),
            (Key::Back, "親フォルダへ / 一覧に戻る"),
            (Key::SwitchFocus, "左右の画面を切り替える"),
            (Key::ToggleLayout, "1画面 / 2画面"),
        ],
    ),
    (
        "検索",
        &[
            (
                Key::SearchStart,
                "文書の中を検索（Enter で決定、Esc でやめる）",
            ),
            (Key::SearchNext, "次の一致"),
            (Key::SearchPrev, "前の一致"),
            (Key::Grep, "フォルダ以下の全ファイルを検索"),
        ],
    ),
    (
        "表示",
        &[
            (Key::NextPage, "次のページ（シート、スライド、章）"),
            (Key::PrevPage, "前のページ"),
            (Key::ScrollRight, "右へスクロール"),
            (Key::ScrollLeft, "左へスクロール"),
            (Key::CycleImageProtocol, "画像の表示方式を切り替える"),
            (Key::RotateRight, "画像を時計回りに 90° 回す"),
            (Key::RotateLeft, "画像を反時計回りに 90° 回す"),
        ],
    ),
    (
        "ブックマーク",
        &[
            (Key::Bookmarks, "フォルダのブックマークの一覧"),
            (Key::AddBookmark, "いまのフォルダをブックマークに加える"),
            // 1〜9 番目はまとめて1行にする（GoBookmark(2..=9) もこの行に出る）
            (Key::GoBookmark(1), "1〜9 番目のブックマークへ移る"),
        ],
    ),
    (
        "その他",
        &[
            (Key::Help, "このヘルプを開く / 閉じる"),
            (Key::Quit, "終了"),
        ],
    ),
];

/// ブックマークの一覧の中だけで効くキー（決まっていて変えられない）。端末版と GUI 版で同じ。
fn bookmark_list_entries(move_keys: &str) -> Vec<Entry> {
    vec![
        fixed(
            "（文字）",
            "一覧の中: 名前やパスで絞り込む（Enter でそこへ移る）",
        ),
        fixed("Insert", "一覧の中: いまのフォルダを加える"),
        fixed("F2", "一覧の中: 名前を変える"),
        Entry {
            keys: move_keys.to_owned(),
            text: "一覧の中: 1つ上 / 下へ動かす（番号が変わる）",
        },
        fixed("Delete", "一覧の中: 一覧から外す（フォルダはそのまま）"),
        fixed("Esc", "一覧を閉じる"),
    ]
}

/// 1〜9 番目のブックマークへ移るキー。既定のままなら「1〜9」とまとめる。
pub fn go_bookmark_keys(keys: &KeyMap) -> String {
    let per: Vec<Vec<String>> = (1..=9).map(|n| keys.labels(Key::GoBookmark(n))).collect();
    let default = per
        .iter()
        .enumerate()
        .all(|(i, l)| l.len() == 1 && l[0] == (i + 1).to_string());
    if default {
        return "1〜9".to_owned();
    }
    let all: Vec<String> = per.into_iter().flatten().collect();
    if all.is_empty() {
        "（なし）".to_owned()
    } else {
        all.join(" ")
    }
}

/// 端末版のヘルプ。`keys` は使用中のキー割り当て。
pub fn tui(keys: &KeyMap) -> Vec<Section> {
    let mut sections: Vec<Section> = TUI_GROUPS
        .iter()
        .map(|(title, items)| Section {
            title,
            entries: items
                .iter()
                .map(|&(action, text)| Entry {
                    keys: match action {
                        Key::GoBookmark(_) => go_bookmark_keys(keys),
                        _ => keys_text(keys, action),
                    },
                    text,
                })
                .collect(),
        })
        .collect();
    if let Some(bm) = sections.iter_mut().find(|s| s.title == "ブックマーク") {
        bm.entries.extend(bookmark_list_entries("C-Up C-Down"));
    }
    if let Some(other) = sections.last_mut() {
        other.entries.push(fixed("C-c", "終了（変えられません）"));
    }
    sections
}

/// GUI 版のヘルプ。設定ファイルで名前の付いた操作は [keys] のキーを出し、GUI だけの操作を足す。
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
    // GUI では Esc は「やめる・閉じる」なので終了には使わない
    let quit: Vec<String> = keys
        .labels(Key::Quit)
        .into_iter()
        .filter(|l| l != "Esc")
        .collect();
    vec![
        Section {
            title: "移動",
            entries: vec![
                e(
                    join(&[&k(Key::Up), &k(Key::Down)]),
                    "本文: 1行上 / 下へ。一覧: 選択を動かして開く",
                ),
                e(k(Key::PageDown), "1画面下へ"),
                e(join(&[&k(Key::PageUp), "Shift+Space"]), "1画面上へ"),
                e(
                    join(&[&k(Key::Top), "/", &k(Key::Bottom)]),
                    "先頭へ / 末尾へ",
                ),
                e(k(Key::Enter), "フォルダに入る / ファイルを開いて本文へ"),
                e(
                    k(Key::Back),
                    "本文から一覧へ / 検索結果からファイル一覧へ / 親フォルダへ",
                ),
                e(
                    k(Key::SwitchFocus),
                    "一覧 / 本文を切り替える（クリックでも。キーの効く側に枠）",
                ),
                e(k(Key::ToggleLayout), "左の一覧を隠す / 出す"),
            ],
        },
        Section {
            title: "検索",
            entries: vec![
                e(
                    join(&[&k(Key::SearchStart), &c("F")]),
                    "文書の中を検索（Enter で次、Shift+Enter で前）",
                ),
                e(join(&[&k(Key::SearchNext), "F3"]), "次の一致"),
                e(join(&[&k(Key::SearchPrev), "Shift+F3"]), "前の一致"),
                e(
                    join(&[&k(Key::Grep), &c("Shift+F")]),
                    "フォルダ以下の全ファイルを検索",
                ),
                fixed("Esc", "検索をやめる / 検索結果を閉じる"),
            ],
        },
        Section {
            title: "表示",
            entries: vec![
                e(
                    join(&[&k(Key::NextPage), &k(Key::PrevPage)]),
                    "次 / 前のページ（シート、スライド、章）",
                ),
                fixed("W", "長い行を折り返す / 折り返さない"),
                e(
                    join(&[&k(Key::ScrollRight), &k(Key::ScrollLeft)]),
                    "右へ / 左へスクロール（幅の広い表。Shift+ホイールでも）",
                ),
                fixed(
                    "P",
                    "PDF のページ表示・HTML の見た目の表示 / 文字だけの表示",
                ),
                fixed("+ - 0", "PDF の拡大 / 縮小 / 幅に合わせる"),
                e(join(&[&c("+"), &c("-")]), "文字を大きく / 小さく"),
                e(
                    k(Key::RotateRight),
                    "画像を時計回りに 90° 回す（画像のある文書）",
                ),
                e(
                    k(Key::RotateLeft),
                    "画像を反時計回りに 90° 回す（画像のある文書）",
                ),
            ],
        },
        Section {
            title: "ブックマーク",
            entries: [
                e(
                    k(Key::Bookmarks),
                    "フォルダのブックマークの一覧（左の「ブックマーク」タブ）",
                ),
                e(k(Key::AddBookmark), "いまのフォルダをブックマークに加える"),
                e(go_bookmark_keys(keys), "1〜9 番目のブックマークへ移る"),
            ]
            .into_iter()
            .chain(bookmark_list_entries(&join(&[&c("↑"), &c("↓")])))
            .collect(),
        },
        Section {
            title: "その他",
            entries: vec![
                e(
                    join(&[&c("R"), "F5"]),
                    "読み直す（画像のない文書では r でも）",
                ),
                e(join(&[&k(Key::Help), "Esc"]), "このヘルプを開く / 閉じる"),
                e(join(&[&quit.join(" "), &c("Q")]), "終了"),
            ],
        },
    ]
}

/// 操作に割り当てたキーを空白で区切って並べる。割り当てがなければ「（なし）」。
fn keys_text(keys: &KeyMap, action: Key) -> String {
    let labels = keys.labels(action);
    if labels.is_empty() {
        "（なし）".to_owned()
    } else {
        labels.join(" ")
    }
}

#[cfg_attr(not(feature = "gui"), allow(dead_code))]
fn join(parts: &[&str]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty() && **p != "（なし）")
        .copied()
        .collect::<Vec<_>>()
        .join(" ")
}

fn fixed(keys: &str, text: &'static str) -> Entry {
    Entry {
        keys: keys.to_owned(),
        text,
    }
}

/// ヘルプを行に並べる（端末版の描画とテスト用）。キーの列は `key_width` 桁にそろえる。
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
            // 2〜9 番目のブックマークは 1 番目の行にまとめて出す
            let action = match action {
                Key::GoBookmark(_) => &Key::GoBookmark(1),
                a => a,
            };
            let n = TUI_GROUPS
                .iter()
                .flat_map(|(_, items)| items.iter())
                .filter(|(a, _)| a == action)
                .count();
            assert_eq!(n, 1, "{name}");
        }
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
        // h は help に移ったので、戻るキーからは外れる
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
        // GUI では Esc で終了しない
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
            // 端末の画像の表示方式は GUI にない。終了は Esc を除いて出す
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
