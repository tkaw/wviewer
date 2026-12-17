# <img src="assets/icon.svg" width="40" align="top" alt=""> wviewer

[English](README.md) | **日本語**

PDF・Word・Excel・PowerPoint・EPUB・CSV・Markdown を閲覧専用で表示する、軽量なTUIドキュメントビューア。
左にファイル一覧、右にプレビューを並べる2画面UIで、1画面表示にも切り替えられます。
`wviewer --gui` で起動すると、同じ機能をウィンドウ（GUI）で使えます（下記）。

> 開発中です。現在はテキスト、Markdown、CSV・TSV、Excel（.xlsx / .xls）、Word（.docx）、PowerPoint（.pptx）、PDF、EPUB（DRM なし）、画像（PNG・JPEG・GIF・BMP・WebP）を表示できます。
> Word・PowerPoint に埋め込まれた図も表示します。Kitty・WezTerm・iTerm2・Sixel 対応端末ではそのまま、それ以外の端末では文字ブロックで描きます。
> テキストの文字コード（UTF-8・Shift_JIS・EUC-JP・UTF-16）は自動で判定します。
> 形式は拡張子ではなくファイルの中身で判定します。

## 速さと大きさ

wviewer は、すぐに起動し、大きなファイルでも最初の画面をすぐに出し、小さな一つのプログラムであることを目指しています。

次の数値は 2026-12-11 に、配布している Linux 版（TUI 版は静的リンクの x86-64 musl、GUI 版は x86-64 glibc）で測ったものです。
環境はクラウドの仮想マシン（Intel Xeon 2.3 GHz の 4 vCPU）で、ファイルは OS のファイルキャッシュに載った状態（2 回目以降の実行）です。
計測には `scripts/bench.py`（[速度の計測](#速度の計測)）を使いました。160×48 の tmux の画面で実際のプログラムを動かして測るので、
描画と画面の読み取りの時間（約 15 ms。小さなファイルを `less` で開いても同じ）を含みます。実際の数値はマシンやディスクで変わります。

| ファイル（TUI） | 最初の画面 | 全体の読み込み | メモリ（読み込み後 / 最大） |
| --- | --- | --- | --- |
| テキスト 4 KB | 15 ms | 17 ms | 5 MB / 5 MB |
| Markdown 0.2 MB（2,000 節） | 21〜26 ms | 24〜28 ms | 6 MB / 7 MB |
| Word 3,000 段落 | 22〜25 ms | 25〜28 ms | 5 MB / 5 MB |
| PowerPoint 200 枚 | 26 ms | 28〜30 ms | 5 MB / 5 MB |
| PDF 500 ページ | 55 ms | 0.77〜0.79 秒 | 10 MB / 20 MB |
| Excel 20 万行 | 65 ms | 0.97 秒 | 19 MB / 27 MB |
| CSV 40 MB（90 万行） | 63〜64 ms | 2.0 秒 | 79 MB / 135 MB |
| テキスト 128 MB | 63〜66 ms | 0.45 秒 | 145 MB / 145 MB |

- **大きなファイルの読み込み中**も、先頭はもう表示されていてスクロールでき、キーはふつうに効きます。
  PageDown の反映はファイルの大きさによらず 4〜5 ms（計測の下限）です。
- **PDF** は、1 ページ目を手早く取り出した下書き（文字を上から順に並べただけで、ヘッダー・フッターや段組みの解析なし）で先に見せ、
  pdf_oxide が全ページを読み終えたら正式な文字に差し替えます。これで最初の画面が 0.25 秒から約 55 ms になりました
  （計測した日は VM が遅く、0.35 秒 → 75 ms）。
- **ファイル一覧の移動**（`j`）では、次のファイルが開いた時と同じ速さ（上の表）で表示されます。
  最近の 16 ファイル（128 MB まで）はメモリに残すので、戻るとすぐに出ます。
- **メモリ**は、ファイルの中身をなるべく 1 回だけ持つようにしています。
  - 表示用の行は、行ごとに文字列を持たず、全行を 1 つの文字列と行の終わりの位置で持ちます。
    UTF-8 のテキストは、読んだ中身をそのまま表示用の行にするので、128 MB のファイルで最大 145 MB です（以前は 320 MB）。
    複製が減ったぶん、読み込みも約 3 割速くなりました（0.61 秒 → 0.45 秒。同じ日に前後を測った比から換算）。
  - **表**（CSV、TSV、Excel）も、全セルの文字を 1 つの文字列と位置（4 バイト。そのため 1 つの表は 4 GiB まで）で持ちます。
    40 MB の CSV で最大メモリは 135 MB です（セルごとに文字列を持っていた時は 522 MB）。
  - Excel（.xlsx）は、シート全体のセルの表を作らずに、セルを読みながら表に足します。20 万行で最大 64 MB → 27 MB です。
- **プログラムの大きさ**: Linux x86-64 の TUI 版（musl）は 10.4 MiB（10,926,048 バイト）のファイル一つです。
  GUI 版（glibc）は 20.3 MiB（21,322,280 バイト）で、同梱の `libpdfium.so` が 7.9 MiB あります。
  ソースコードの色付けでそれぞれ 0.5 MiB 増えました（直前は 9.9 MiB と 19.8 MiB）。言語の定義が 0.15 MiB、残りが syntect とその正規表現です。
  TUI 版のコードの約 3 分の 1 は PDF の読み込み（pdf_oxide）で、次が Rust の標準ライブラリと画像の読み込みです。
  PDF の読み込みが使うライブラリ（正規表現、フォント、暗号の解除など）はサイズ優先、ほかは速さ優先で最適化し、
  プログラム全体のリンク時最適化（`lto = "fat"`）と合わせて、文書・画像の読み込み時間を変えずに 10.7 MiB から 9.8 MiB にしました。
- **ソースコードの色付け**（2026-12-16 に、入れる前と後を同じ日に交互に測りました。この日は表の日よりマシンが遅めでした）:
  4 KB の Rust のファイルで最初の画面は 17〜19 ms（入れる前は 16〜20 ms）、メモリは 6 MB（5 MB）、
  1.9 MB のファイルで 28〜41 ms（26〜33 ms）、10 MB（7 MB）です。PageDown は 6〜8 ms のままです。
  言語の選択と正規表現の組み立ては裏のスレッドで行うので、最初の画面はそれを待ちません
  （画面の側で組み立てると 4 KB のファイルで 135 ms かかりました）。裏のスレッドは 1 秒に約 0.5 MB 読むので、
  1.9 MB のファイルの末尾へ飛ぶと、約 4 秒以内に色が付きます。ほかの形式の速さは変わりません。
- **GUI 版**は起動から 90〜125 ms でウィンドウが出ます。メモリは Xvfb 上で 128 MB（PDF のページ表示中は 170 MB）で、
  そのうち約 70 MB はこの仮想マシンのソフトウェア OpenGL（Mesa llvmpipe）です。GPU のドライバでは変わります。
- glibc 版は musl 版より大きなファイルを速く読みます（CSV 40 MB で 1.36 秒、Excel 0.57 秒、PDF 0.43 秒）。
  musl のメモリ確保が遅いためです。ただし読み込み後に持ったままのメモリは多くなります。

### 速度の計測

`scripts/bench.py` はテスト用のファイルを作り、実際のプログラムでそれぞれを開く時間を測ります。
Python 3 と tmux が要ります。ファイルを作るには `pip install openpyxl python-docx python-pptx reportlab` が要ります。

```sh
python3 scripts/bench.py corpus /tmp/wvcorpus
cargo build --release
python3 scripts/bench.py tui target/release/wviewer /tmp/wvcorpus
# GUI: ウィンドウが出るまでの時間とメモリ（X サーバーと xdotool が要る）
Xvfb :99 & DISPLAY=:99 python3 scripts/bench.py gui target/release/wviewer /tmp/wvcorpus
```

配布している Linux 版（musl）を測るには、`rustup target add x86_64-unknown-linux-musl` の後
`cargo build --release --no-default-features --target x86_64-unknown-linux-musl` でビルドします。
行・ページごとに動くコードを変えたときは、musl 版でも測ってください。

リリースビルドは速さ優先の最適化（`opt-level = 3`）で、`Cargo.toml` の `[profile.release.package]` に並べた依存だけを
サイズ優先（`opt-level = "s"`）にしています。全体をサイズ優先にすると TUI 版は 8.5 MiB になりますが、
大きなファイルの読み込みが 5〜30%、大きな画像の表示が 2〜3 割遅くなるので、速さが変わらなかったライブラリだけを並べています
（PDF の読み込み本体も入れるとさらに 0.6 MiB 減りますが、500 ページの PDF の読み込みが 6% 遅くなります）。
増やすときは、同じ日に前後の `bench.py tui`（大きな画像も）を比べてください。

## インストール

[Releases](https://github.com/tkaw/wviewer/releases) から OS に合ったファイルを取って展開し、
中の `wviewer`（Windows は `wviewer.exe`）をパスの通った場所に置いてください。

| OS | ファイル |
| --- | --- |
| Linux（x86_64 / ARM64） | `wviewer-<版>-x86_64-unknown-linux-musl.tar.gz` / `aarch64-unknown-linux-musl` |
| macOS（Intel / Apple シリコン） | `wviewer-<版>-x86_64-apple-darwin.tar.gz` / `aarch64-apple-darwin` |
| Windows（x64 / ARM64） | `wviewer-<版>-x86_64-pc-windows-msvc.zip` / `aarch64-pc-windows-msvc` |

Linux 版（musl）は静的リンクなので、ディストリビューションを問わず動きます。ただし GUI 版は含みません。
GUI も使う場合は `wviewer-<版>-x86_64-unknown-linux-gnu.tar.gz` を取ってください（HTML を見た目どおりに表示するには `libwebkit2gtk-4.1-0` が要ります。なければ HTML は文字で表示します）。glibc 2.39 以上（Ubuntu 24.04・Debian 13・Fedora 40 以降）が要ります。
macOS で「開発元を確認できない」と止められた時は `xattr -d com.apple.quarantine wviewer libpdfium.dylib` を実行してください。

ソースからビルドする場合は `cargo install --git https://github.com/tkaw/wviewer` です。
GUI 版を含めずに小さく作るなら `--no-default-features` を付けてください（バイナリが約 21MB → 約 11MB）。
Linux でも WebKitGTK や GTK の開発用パッケージなしでビルドできます。HTML の表示に使う WebKitGTK は起動後に探して読み込み、
入っていれば見た目どおりに、なければ文字で表示します（Ubuntu / Debian なら `sudo apt install libwebkit2gtk-4.1-0`）。
手元で試すときは `cargo run --release -- --gui` のようにリリースビルドで動かすと、大きなファイルでも軽く動きます。

## 使い方

```sh
wviewer [ディレクトリ または ファイル]

# ウィンドウ（GUI）で開く
wviewer --gui [ディレクトリ または ファイル]

# TUI を開かずに表示内容を標準出力に書き出す
wviewer --dump ファイル

# ディレクトリ以下のファイルの中身を横断して検索する（grep のように一致した行を出す）
wviewer --grep 検索語 [ディレクトリ]

# 既定の設定ファイルを書き出す
wviewer --print-config > ~/.config/wviewer/config.toml

# Linux のデスクトップにアイコンとアプリを登録する（下記「アイコン（Linux）」）
wviewer --install-desktop
```

| キー | 操作 |
| --- | --- |
| `j` / `k` / `↑` / `↓` | 選択の移動、またはプレビューのスクロール |
| `Space` / `PageUp` | 1ページ進む / 戻る |
| `g` / `G` | 先頭 / 末尾 |
| `Enter` / `l` | ディレクトリに入る、ファイルをプレビューで開く |
| `Backspace` / `h` | 親ディレクトリへ、またはファイル一覧に戻る |
| `Tab` | 左右のペインを切り替え |
| `v` | 1画面 / 2画面の切り替え |
| `/` | プレビュー内を検索（`Enter` で確定、`Esc` で取り消し） |
| `n` / `N` | 次 / 前の一致へ |
| `F` | 今のディレクトリ以下の全ファイルを横断して検索（下記） |
| `]` / `[` | 次 / 前のページ（シート、スライド）へ |
| `>` / `<`（`L` / `H`） | 横スクロール |
| `i` | 画像の表示方式を切り替え（Kitty → Sixel → iTerm2 → 文字ブロック） |
| `r` / `R` | 画像を時計回り / 反時計回りに 90° 回す（別のファイルを開くと元に戻る） |
| `b` / `B` / `1`〜`9` | フォルダのブックマーク: 一覧 / いまのフォルダを加える / 1〜9 番目へ移る（下記） |
| `?` / `F1` | キー操作の一覧を出す（`?`・`F1`・`Esc` で閉じる） |
| `q` / `Esc` | 終了 |

キーは設定ファイルで変えられます。ヘルプ画面（`?` / `F1`）には、変えた分も含めて今効いているキーが出ます。`b` は [wfiler](https://github.com/tkaw/wfiler) と同じくブックマークの一覧です。`less` のように `b` で1ページ戻したい時は `page_up = ["b", "PageUp"]` と書きます（`b` はブックマークから外れます）。

### 横断検索

`F` で検索語を入れて `Enter` を押すと、今のディレクトリ以下（サブディレクトリも含む）の全ファイルを裏で検索し、
左のペインに一致した行をファイルごとに並べます。`j` / `k` で一致を選ぶと、右のプレビューがそのファイルの一致した行に移ります。

- Word・Excel・PowerPoint・PDF・EPUB も、表示されるテキストの中を探します（Shift_JIS などのテキストも同様）。大文字小文字は区別しません。
- `Enter` でプレビューに入り、`n` / `N` でそのファイルの中の一致を順に見られます。`Backspace` / `h` で結果一覧に戻ります。
- 結果一覧で `Backspace` / `h` を押すとファイル一覧に戻ります。`F` の後に何も入れずに `Enter` を押すと、前回の結果をもう一度開きます。
- 隠しファイル（`.` で始まるもの）は、設定の `show_hidden` が有効な時だけ探します。一致が 10,000 件を超えたら打ち切ります。

### フォルダのブックマーク

よく見るフォルダをブックマークしておき、すぐに戻れます。キーは [wfiler](https://github.com/tkaw/wfiler) と同じです（TUI 版・GUI 版とも）。
`B` でいまのフォルダをブックマークします。名前（例: `本棚`）を付けても、空のままにしてパスを表示させてもかまいません。
`b` で一覧を開きます（ファイル一覧の代わりに出ます）。先頭の 9 件には番号が付き、`1`〜`9` を押すと一覧を開かずにそのブックマークへ移ります。

一覧では、文字を打つと名前やパスで絞り込み、`↑` / `↓` で選んで `Enter` で移ります。ほかのキー:

| キー | 操作 |
| --- | --- |
| `Insert` | いまのフォルダを加える |
| `F2` | 名前を変える |
| `Ctrl+↑` / `Ctrl+↓`（または `Alt+↑` / `Alt+↓`） | ブックマークを上 / 下へ動かす（番号が変わる） |
| `Delete` | ブックマークから外す（フォルダそのものは触らない） |
| `Esc` | 閉じる |

見つからないフォルダ（消した、つないでいないドライブにある）も一覧に残り、暗く「（見つかりません）」と出ます。`Delete` で外せます。
GUI 版では左のパネルの「ブックマーク」タブが一覧で、同じ操作のボタンがあります。ダブルクリックでそのフォルダへ移ります。

ブックマークは設定ファイルと同じフォルダの `bookmarks.toml` に保存します: `~/.config/wviewer/bookmarks.toml`（`$XDG_CONFIG_HOME` があればその下、
Windows は `%APPDATA%\wviewer\bookmarks.toml`。環境変数 `WVIEWER_BOOKMARKS` で別の場所にできます）。`WVIEWER_CONFIG` で設定ファイルを別の場所にしても、ここに置きます。
ただの TOML なので、手で直したり、バックアップしたり、別のマシンに写したりしやすい形です（wfiler と同じ書き方）:

```toml
[[bookmark]]
name = "本棚"
path = "~/books"        # 絶対パス、または ~（ホーム）で始まるパス

[[bookmark]]
path = 'D:\Documents'   # ' で囲むと \ をそのまま書ける
```

ファイルの中の順が一覧の順（`1`〜`9` の順）です。
一覧を開く時と変更の前に、ファイルが変わっていれば（手で直した、ほかの wviewer が書いた）読み直すので、手で直した分を上書きしません。
書き間違いがあればステータス行で知らせ、直すまでブックマークを保存しません。wviewer が書き直す時、ファイルの中のコメントは残りません。
設定ファイルと同じく自分だけが読めるように書き（0600）、ほかの利用者が書き換えられる間（ブックマークを別の場所へ向けられるため）と 1 MiB を超える時は使いません。

### 続きから読む

ファイルごとに最後に読んでいた位置を覚えておき、次にそのファイルを開くとそこから表示します（TUI・GUI の両方）。
文字の表示では行、GUI の PDF のページ表示ではページとその中の位置、HTML の見た目の表示ではスクロール位置を覚えます。
先頭に戻してから離れたファイルは忘れます。横断検索の結果から開いた時は、一致した箇所を優先します。

覚えた位置は `~/.local/state/wviewer/positions.tsv`（`$XDG_STATE_HOME` があればその下、Windows は `%LOCALAPPDATA%\wviewer\positions.tsv`）に、
新しく読んだものから 1,000 件まで保存します。読んだ文書の場所の一覧なので、自分だけが読めるように保存します（Linux・macOS では 0600）。
覚えないようにするには、設定の `remember_position = false` にします。

### ソースコードの色付け

ソースコードや設定ファイルは、TUI・GUI の両方で色を付けて表示します。コメント、文字列、数や定数、予約語、型、
関数名やキー、タグや見出し、差分の追加行と削除行を色分けします。

- 言語: C、C++、C#、Go、Java、JavaScript、JSON、Lua、Perl、PHP、Python、Ruby、Rust、SQL、
  シェルスクリプト（bash、zsh など）、Windows のバッチファイル、CSS、HTML、XML、YAML、TOML、Java の properties、Makefile、差分（diff）。
  ファイル名と拡張子で言語を選び、分からなければ 1 行目（`#!/bin/sh` や `<?xml` など）で選びます。
  ほかのテキスト（.txt やログ）は色なしのまま、Markdown はこれまでどおり整形して表示します。
- 色を付けるのは画面に見えている行だけです。前の方から続くコメントや文字列も正しく色分けできるよう、
  裏のスレッドがファイルの頭から読み進めます。そこまで読み終えていない所（大きなファイルで末尾へ飛んだ直後など）は、
  しばらく色なしで表示します（1 秒に約 0.5 MB 読みます）。
- 2 MiB を超えるファイルと、1 行が 10,000 バイトを超える行のあるファイル（圧縮した JavaScript など）には、画面を待たせないよう色を付けません。
- ステータス行には「テキスト」の代わりに言語の名前を出します。
- TUI 版は端末の 16 色を使うので、端末の配色に合います。色は `[colors]` の `syntax_comment`、`syntax_string`、`syntax_constant`、
  `syntax_keyword`、`syntax_type`、`syntax_function`、`syntax_tag`、`syntax_inserted`、`syntax_deleted` で変えられます。
  色付けをやめるには `[display]` の `syntax_highlight = false` にします。GUI 版は暗い配色と明るい配色それぞれに合う色を使います。
- 言語の定義は Sublime Text のもので、[syntect](https://github.com/trishume/syntect) で読みます。
  プログラムを小さく保つため、よく使う言語だけを入れています（[速さと大きさ](#速さと大きさ)）。TOML は wviewer 独自の定義です。

## 設定ファイル

`~/.config/wviewer/config.toml`（Windows は `%APPDATA%\wviewer\config.toml`、環境変数 `WVIEWER_CONFIG` で場所を指定可）に書きます。
`wviewer --help` で実際に読む場所を確認できます。ファイルがなければ既定値で動きます。
書けるのは次の3つで、変えたい項目だけを書けば十分です。全項目と説明は `wviewer --print-config` で出せます。

```toml
[display]
layout = "single"        # 起動時に1画面で開く
file_pane_percent = 25   # ファイル一覧の幅（%）
show_hidden = true       # . で始まるファイルも出す
tab_width = 4
ambiguous_wide = true    # 下の「日本語の表示幅」を参照
image = "blocks"         # auto / kitty / sixel / iterm2 / blocks / off
language = "ja"          # 画面の言語: auto / en / ja

[colors]
border_focused = "#ff8800"
match_bg = "light magenta"

[keys]
quit = ["q", "C-q"]
page_down = ["Space", "C-f"]
page_up = ["b", "C-b"]   # less のように b で戻す（ブックマークは別のキーに）
bookmarks = "m"
```

画面の文言（ステータス行、メッセージ、ヘルプ、`--help`、GUI の表示）は英語で、ロケールが日本語の時
（`LC_ALL`・`LC_MESSAGES`・`LANG` が `ja` で始まる、Windows・macOS では OS の言語が日本語）は日本語になります。`language = "en"` か `"ja"` で固定できます。

書き間違いがあると、起動時に下のステータス行で知らせます（構文の誤りの時は全項目を既定値にします）。

ほかの利用者が書き換えられる設定ファイル（Linux・macOS で、ファイルかその上のフォルダが別の利用者の持ち物、
またはグループ・ほかの人に書き込みを許しているもの）と、1 MiB を超えるものは使わず、既定値で動きます（理由はステータス行に出ます）。

## 日本語の表示幅

全角文字は2桁、半角カナや結合文字（濁点など）も含めて、表の列ぞろえ・長いセルの折り返し・横スクロール・タブ位置を表示幅で計算します。
横スクロールで全角文字の途中から表示する時は、その文字を空白にして後ろの桁がずれないようにしています。

「○」「※」「─」のような幅が曖昧な文字を全角で表示する設定の端末（iTerm2 の「Ambiguous characters are double-width」など）では、
`ambiguous_wide = true` にすると罫線・枠・省略記号を ASCII で描くので画面が崩れません。
ただし文書の本文に含まれる曖昧な幅の文字はそのまま出すため、その行だけ右端がずれることがあります。

## GUI 版

`wviewer --gui`（または `-g`）で起動します。ファイルの読み込みと検索は TUI 版と同じで、表示だけをウィンドウで行います。

- PDF は PDF リーダーと同じように、ページをそのまま描いて表示します（下記「PDF のページ表示」）。
- HTML はブラウザと同じように、見た目通りに表示します（下記「HTML の表示」）。
- 表は罫線つきの表として、見出しは大きな文字で、画像は元の大きさ（ウィンドウに収まらなければ縮小）で表示します。
- 長い行は折り返します（`W` か右上のボタンで切り替え）。本文が 2 万行を超える文書は、速さのため折り返しません。ウィンドウより広い表は折り返す時も縮めず、スクロールバー・`Shift` + ホイール・`>` / `<` で横にスクロールして見ます。
- 本文の文字はマウスで選んでコピーできます。表の行はダブルクリックで、タブ区切りでコピーします。
- ファイルやフォルダをウィンドウにドロップしても開けます。
- 日本語はシステムのフォントで表示します（Windows は游ゴシック・メイリオ、macOS はヒラギノなど）。

| キー | 操作 |
| --- | --- |
| `↑` / `↓`（`j` / `k`） | 一覧では選択を移動して開く。本文では1行ずつスクロール |
| `Tab` | キーの効く側を一覧 / 本文で切り替える（クリックでも。効く側に枠が付く） |
| `Enter` / `→`（`l`） | ディレクトリに入る。ファイルなら開いて本文へ |
| `Backspace` / `←`（`h`） | 本文からは一覧へ、横断検索の結果からはファイル一覧へ、ファイル一覧からは親ディレクトリへ |
| `v` | 左の一覧を隠す / 出す |
| `Space` / `PageDown`、`Shift+Space` / `PageUp` | プレビューを1画面進める / 戻す |
| `Home` / `End`（`g` / `G`） | 先頭 / 末尾 |
| `Ctrl+F` / `/` | 文書内を検索（`Enter` で次、`Shift+Enter` で前） |
| `n` / `N`、`F3` / `Shift+F3` | 次 / 前の一致へ |
| `Ctrl+Shift+F` / `F` | フォルダ内を横断検索 |
| `b` / `Shift+B` / `1`〜`9` | フォルダのブックマーク: 一覧 / いまのフォルダを加える / 1〜9 番目へ移る |
| `]` / `[` | 次 / 前のページ（シート、スライド）へ |
| `W` | 折り返しの切り替え |
| `>` / `<`（`Shift+L` / `Shift+H`） | 右へ / 左へスクロール（幅の広い表） |
| `P` | PDF のページ表示・HTML の見た目表示 / 文字表示の切り替え |
| `+` / `-` / `0` | PDF の拡大 / 縮小 / 幅に合わせる |
| `r` / `R` | 画像のある文書では、画像を時計回り / 反時計回りに 90° 回す |
| `R` / `Ctrl+R` / `F5` | 読み直す（画像のある文書では `Ctrl+R` か `F5`） |
| `Ctrl` + `+` / `-` | 文字の拡大 / 縮小 |
| `?` / `F1` | キー操作の一覧を出す（右上の `?` ボタンでも） |
| `q` / `Ctrl+Q` | 終了 |
| `Esc` | 検索をやめる / 横断検索の結果を閉じる（GUI 版では終了しません） |

上の表の操作のうち名前の付いたもの（移動、検索、ページ、横スクロール、画像の回転、ブックマーク、ヘルプ、終了など）は、端末版と同じく設定ファイルの `[keys]` に従います。`W`、`P`、`+` / `-` / `0`、`Ctrl` のついたキー、`F3`、`F5`、`Shift+Space` は GUI 版だけのキーで、変えられません。

### アイコン（Linux）

Linux のデスクトップ（GNOME・KDE など）は、タスクバーやアプリ一覧のアイコンを `.desktop` ファイルから探します（Wayland ではアプリからウィンドウにアイコンを渡せません）。
登録していないと、歯車などの汎用のアイコンになります。次のコマンドで、アイコンと `.desktop` ファイルを自分のホームに置きます。

```sh
wviewer --install-desktop
```

`~/.local/share/icons/hicolor/256x256/apps/wviewer.png` と `~/.local/share/applications/wviewer.desktop` を書き込みます。
GNOME は `Exec=` のプログラムが `PATH` に見つからない `.desktop` を無視するので、`Exec=` には実行中の wviewer のフルパスを書きます。実行ファイルを移したら、もう一度実行してください。
アイコンが変わらなければ一度ログアウトしてください。消すときは、この 2 つのファイルを削除します。
Windows と macOS では、何もしなくても実行中のウィンドウ（タスクバー・Dock）にアイコンが出ます。

### PDF のページ表示

PDF のページは [pdfium](https://pdfium.googlesource.com/pdfium/)（Chrome の PDF 表示に使われているライブラリ）で描きます。
Releases の GUI 入りの版には pdfium（`libpdfium.so` / `libpdfium.dylib` / `pdfium.dll`）を同梱しているので、`wviewer` と同じフォルダに置いたままにしてください。

- 文書内検索の一致はページの上に色を付けて示し、`n` / `N` で順に移ります。横断検索の結果から開くと、そのページの一致箇所に移ります。
- pdfium が見つからない時は、これまでどおり PDF の文字だけを表示します（下のステータス欄にそう出ます）。

ソースからビルドした場合は、[pdfium-binaries](https://github.com/bblanchon/pdfium-binaries/releases) から OS に合ったファイル
（例: Linux は `pdfium-linux-x64.tgz`、Apple シリコンの Mac は `pdfium-mac-arm64.tgz`、Windows は `pdfium-win-x64.tgz`）を取って展開し、
中の `lib/libpdfium.*`（Windows は `bin/pdfium.dll`）を次のどれかに置いてください。

1. 環境変数 `WVIEWER_PDFIUM` で指定した場所（ファイルか、それを置いたフォルダ）
2. `wviewer` の実行ファイルと同じフォルダ（`cargo run --release` なら `target/release/`）
3. 設定ファイルと同じフォルダ（`wviewer --help` に場所が出ます）
4. システムのライブラリの場所

### HTML の表示

`.html` / `.htm` / `.xhtml` のファイルは、OS に入っているブラウザのエンジンで表示します
（Windows は WebView2、macOS は WKWebView、Linux は WebKitGTK）。CSS や画像などの相対パスもそのまま読み込みます。

- ページの中のリンクをクリックすると、行き先を wviewer で開きます。手元のファイル（HTML・PDF・Markdown など）は一覧もそのフォルダに移り、
  `#` 付きのリンクはその場所を表示します。Web のリンク（http / https / mailto）は、行き先の URL を見せて確かめてから OS のブラウザで開きます
  （`Y` か「ブラウザで開く」で開き、`Enter` / `Esc` / `N` は開きません）。
- 見るだけで何かが動いたり、外と通信したりしないよう、ページの中のスクリプトは動かさず、Web 上の画像や CSS も読み込みません
  （手元のファイルの CSS や画像は読み込みます）。ページが勝手に Web へ移ったり、新しいウィンドウを開いたり、ダウンロードしたりもしません。
  macOS 13 以前では Web 上の画像などを止められません（詳しくは [docs/DESIGN.ja.md](docs/DESIGN.ja.md#セキュリティ方針)）。
- 文書内検索（`Ctrl+F` → `Enter`、`n` / `N`）はページの中を探して選びます。横断検索の結果から開くと、その語の箇所に移ります。
- `Space` / `PageDown` などのキーでページを送れます。ページをクリックすると、キー入力はページの側（矢印でのスクロールなど）に移り、一覧をクリックすると戻ります。
- `P` か右上の「見た目で表示」で、これまでどおりの文字（HTML のソース）の表示に切り替えられます。
- Linux の WebView は X11 の窓にしか埋め込めないため、Wayland のデスクトップでは XWayland で起動して表示します（XWayland と `libxkbcommon-x11` が要ります。たいていのデスクトップには入っています）。
  XWayland を使わず Wayland のまま起動したい時は、環境変数 `WVIEWER_WAYLAND=1` を付けます（HTML は文字で表示します）。
- XWayland で起動できない時や、WebKitGTK（`libwebkit2gtk-4.1-0`）が入っていない時などは文字で表示します（下のステータス欄に理由が出ます）。
- ページは表示中の時だけ動き、ほかのファイルに移ると止めます。

### EPUB の表示

EPUB（DRM のかかっていないもの）は、TUI では章ごとの文字で表示します（`[` / `]` で前後の章へ。ルビの読みは外します）。
GUI では HTML と同じしくみで、章を本のとおりの見た目（CSS・画像・ルビ）で表示します。

- 章の上の帯で、前後の章へ移ったり（`[` / `]` でも）、目次から章や節を選んだりできます。
- 章の中のリンク（注や別の章へのリンク）も、そのまま本の中で移ります。
- 横断検索の結果から開くと、その章の該当箇所に移って選びます。続きから読む位置は、章と章の中のスクロール位置を覚えます。
- 表示のために一時フォルダへ展開し、終わる時に消します。DRM で保護された本は「表示できません」と出します。

## 計画

1. 技術選定と雛形づくり（Rust + ratatui）✓
2. 共通ビューアの土台（中身による形式判定、検索、ページ移動、画面分割）✓
3. 形式ごとの対応：CSV・Excel → Markdown → Word → PowerPoint → PDF、画像表示 ✓
4. 仕上げ（設定ファイル、日本語の表示幅、配布用ビルド）✓

## リリースの作り方

`Cargo.toml` の `version` を上げてコミットし、同じ版のタグを push すると、GitHub Actions が各 OS 向けのバイナリを作り、Release を**下書き**で作ります。
中身とチェックサムを確かめてから、GitHub の Releases の画面で「Publish release」を押して公開します。

```sh
git tag v0.2.0
git push origin v0.2.0
```

Release には各ファイルの SHA-256 を `SHA256SUMS.txt` として載せます。取ったファイルは次のように確かめられます。

```sh
sha256sum -c --ignore-missing SHA256SUMS.txt
# リポジトリを公開した後は、GitHub Actions で作られたことも確かめられる（provenance）
gh attestation verify wviewer-v0.2.0-x86_64-unknown-linux-musl.tar.gz --repo tkaw/wviewer
```

依存のクレートは CI の `cargo deny`（規則は `deny.toml`）で、既知の脆弱性・保守終了・ライセンス・出どころを push ごとと毎週調べます。

## 画像の表示方式

起動時に端末へ問い合わせて、Kitty・Sixel・iTerm2・文字ブロックのどれで描くかを決めます。
判定が合わない場合は `i` キーで切り替えるか、設定ファイルの `image` か環境変数で指定してください（環境変数が優先）。

```sh
WVIEWER_IMAGE=kitty wviewer   # kitty / sixel / iterm2 / blocks
```

`r` / `R` で画像を 90° ずつ回せます（キーは設定ファイルの `rotate_right` / `rotate_left` で変えられます）。
写真に書かれた向き（EXIF の Orientation）は、開いた時に自動で反映します。

tmux の中では、画像の表示がうまくいかないことがあります。

## セキュリティ

脆弱性の報告は [SECURITY.md](SECURITY.md#セキュリティポリシー) を見てください。安全の方針と対策の一覧は [docs/DESIGN.ja.md](docs/DESIGN.ja.md#セキュリティ方針) にあります。

## ライセンス

[MIT License](LICENSE) です。

ソースコードの色付けに使う言語の定義は [sublimehq/Packages](https://github.com/sublimehq/Packages) のものです
（syntect に同梱のもの。「複製・使用・改変・販売・配布を許諾する」という緩いライセンスです）。

GUI 版の配布物に同梱している pdfium（[bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries)）は、
それ自身のライセンスに従います（同梱の `LICENSE-pdfium.txt` を見てください）。
