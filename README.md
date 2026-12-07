# wviewer

PDF・Word・Excel・PowerPoint・CSV・Markdown を閲覧専用で表示する、軽量なTUIドキュメントビューア。
左にファイル一覧、右にプレビューを並べる2画面UIで、1画面表示にも切り替えられます。

> 開発中です。現在はテキスト、Markdown、CSV・TSV、Excel（.xlsx / .xls）、Word（.docx）、PowerPoint（.pptx）、PDF、画像（PNG・JPEG・GIF・BMP・WebP）を表示できます。
> Word・PowerPoint に埋め込まれた図も表示します。Kitty・WezTerm・iTerm2・Sixel 対応端末ではそのまま、それ以外の端末では文字ブロックで描きます。
> テキストの文字コード（UTF-8・Shift_JIS・EUC-JP・UTF-16）は自動で判定します。
> 形式は拡張子ではなくファイルの中身で判定します。

## 使い方

```sh
cargo run --release -- [ディレクトリ または ファイル]

# TUI を開かずに表示内容を標準出力に書き出す
cargo run --release -- --dump ファイル
```

| キー | 操作 |
| --- | --- |
| `j` / `k` / `↑` / `↓` | 選択の移動、またはプレビューのスクロール |
| `Space` / `b` | 1ページ進む / 戻る |
| `g` / `G` | 先頭 / 末尾 |
| `Enter` / `l` | ディレクトリに入る、ファイルをプレビューで開く |
| `Backspace` / `h` | 親ディレクトリへ、またはファイル一覧に戻る |
| `Tab` | 左右のペインを切り替え |
| `v` | 1画面 / 2画面の切り替え |
| `/` | プレビュー内を検索（`Enter` で確定、`Esc` で取り消し） |
| `n` / `N` | 次 / 前の一致へ |
| `]` / `[` | 次 / 前のページ（シート、スライド）へ |
| `>` / `<`（`L` / `H`） | 横スクロール |
| `i` | 画像の表示方式を切り替え（Kitty → Sixel → iTerm2 → 文字ブロック） |
| `q` / `Esc` | 終了 |

## 計画

1. 技術選定と雛形づくり（Rust + ratatui）✓
2. 共通ビューアの土台（中身による形式判定、検索、ページ移動、画面分割）✓
3. 形式ごとの対応：CSV・Excel → Markdown → Word → PowerPoint → PDF、画像表示 ✓
4. 仕上げ（設定ファイル、日本語の表示幅、配布用ビルド）

## 画像の表示方式

起動時に端末へ問い合わせて、Kitty・Sixel・iTerm2・文字ブロックのどれで描くかを決めます。
判定が合わない場合は `i` キーで切り替えるか、環境変数で指定してください。

```sh
WVIEWER_IMAGE=kitty wviewer   # kitty / sixel / iterm2 / blocks
```

tmux の中では、画像の表示がうまくいかないことがあります。
