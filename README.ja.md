# <img src="assets/icon.svg" width="40" align="top" alt=""> wviewer

[English](README.md) | **日本語**

PDF・Word・Excel・PowerPoint・EPUB・CSV・Markdown を閲覧専用で表示する、軽量なTUIドキュメントビューア。
左にファイル一覧、右にプレビューを並べる2画面UIで、1画面表示にも切り替えられます。
`wviewer --gui` で起動すると、同じ機能をウィンドウ（GUI）で使えます（下記）。

このアプリのコードは、Claude Code（Anthropic の生成 AI によるコーディングツール）で生成しています。
機能や方針の判断と動作確認は、メンテナが行っています。
詳しくは[このプロジェクトの作り方](#このプロジェクトの作り方)をご覧ください。

> 開発中です。現在はテキスト、Markdown、CSV・TSV、Excel（.xlsx / .xls）、Word（.docx）、PowerPoint（.pptx）、PDF、EPUB（DRM なし）、画像（PNG・JPEG・GIF・BMP・WebP）を表示できます。
> Word・PowerPoint に埋め込まれた図も表示します。Kitty・WezTerm・iTerm2・Sixel 対応端末ではそのまま、それ以外の端末では文字ブロックで描きます。
> テキストの文字コード（UTF-8・Shift_JIS・EUC-JP・UTF-16）は自動で判定します。
> 形式は拡張子ではなくファイルの中身で判定します。

## 目次

- [速さと大きさ](#速さと大きさ)
- [インストール](#インストール): [ソースから](#ソースから)、[ソースから作った時の PDF のページ表示](#ソースから作った時の-pdf-のページ表示)、
  [Linux のデスクトップのアイコン](#linux-のデスクトップのアイコン)
- [使い方](#使い方)と [GUI 版](#gui-版)。細かいことはすべて[仕様書](docs/SPEC.ja.md)にあります
- [設定ファイル](#設定ファイル)
- [構成](#構成): [速度の計測](#速度の計測)、[依存関係の点検](#依存関係の点検)、
  [リリースの作り方](#リリースの作り方)
- [このプロジェクトの作り方](#このプロジェクトの作り方)、[セキュリティ](#セキュリティ)、[ライセンス](#ライセンス)、
  [変更履歴](CHANGELOG.ja.md)
- 開発する人向け: [設計](docs/DESIGN.ja.md)（構成、安全方針、決定の記録）と
  [テスト設計](docs/TESTING.ja.md)（テストが何を守るか、リリース前の手動確認）、
  [テストの記録](docs/test-records/)（リリースごとに確かめたこと）、
  [開発の手引き](CONTRIBUTING.ja.md)（準備、文書とテストの決まり、キー操作の足し方）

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
  GUI 版（glibc）は 21.9 MiB（22,951,800 バイト、2026-12-24）で、同梱の `libpdfium.so` が 7.9 MiB あります。
  数式の表示で 1.5 MiB 増えました（直前は 20.4 MiB）。うち 0.5 MiB はフォントです。TUI 版には入っていません。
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

### ソースから

ソースからビルドする場合は `cargo install --git https://github.com/tkaw/wviewer` です。
GUI 版を含めずに小さく作るなら `--no-default-features` を付けてください（バイナリが約 21MB → 約 11MB）。
Linux でも WebKitGTK や GTK の開発用パッケージなしでビルドできます。HTML の表示に使う WebKitGTK は起動後に探して読み込み、
入っていれば見た目どおりに、なければ文字で表示します（Ubuntu / Debian なら `sudo apt install libwebkit2gtk-4.1-0`）。
手元で試すときは `cargo run --release -- --gui` のようにリリースビルドで動かすと、大きなファイルでも軽く動きます。

### ソースから作った時の PDF のページ表示

Releases の GUI 入りの版には、PDF のページを描く [pdfium](https://pdfium.googlesource.com/pdfium/)
（`libpdfium.so` / `libpdfium.dylib` / `pdfium.dll`）を同梱しているので、`wviewer` と同じフォルダに置いたままにしてください。
ソースからビルドした場合は、[pdfium-binaries](https://github.com/bblanchon/pdfium-binaries/releases) から OS に合ったファイル
（例: Linux は `pdfium-linux-x64.tgz`、Apple シリコンの Mac は `pdfium-mac-arm64.tgz`、Windows は `pdfium-win-x64.tgz`）を取って展開し、
中の `lib/libpdfium.*`（Windows は `bin/pdfium.dll`）を実行ファイルの隣（`cargo run --release` なら `target/release/`）か、
[GUI-2](docs/SPEC.ja.md#gui-2-pdf-のページ表示) に挙げたほかの場所に置いてください。なければ PDF は文字で表示します。

### Linux のデスクトップのアイコン

Linux のデスクトップはアプリのアイコンを `.desktop` ファイルから探すので、登録していないと GUI のウィンドウは歯車などの汎用のアイコンになります。
`wviewer --install-desktop` を 1 度実行すると、アイコンと `.desktop` ファイルを自分のホームに置きます
（詳しくは [GUI-5](docs/SPEC.ja.md#gui-5-linux-のアイコン)）。Windows と macOS では何もしなくてもアイコンが出ます。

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
```

よく使うキー:

| キー | 操作 |
| --- | --- |
| `j` / `k` / `↑` / `↓` | 選択の移動、またはプレビューのスクロール |
| `Space` / `PageUp` | 1 ページ進む / 戻る |
| `g` / `G` | 先頭 / 末尾 |
| `Enter` / `l` | ディレクトリに入る、ファイルをプレビューで開く |
| `Backspace` / `h` | 親ディレクトリへ、またはファイル一覧に戻る |
| `Tab` / `v` | ペインの切り替え / 1 画面と 2 画面の切り替え |
| `/`、`n` / `N` | プレビュー内を検索、次 / 前の一致へ |
| `F` | 今のディレクトリ以下の全ファイルを横断して検索 |
| `]` / `[` | 次 / 前のページ（シート、スライド、章）へ |
| `>` / `<` | 横スクロール |
| `i`、`r` / `R` | 画像の表示方式の切り替え、画像を回す |
| `o` | 最近見たファイルの一覧 |
| `b` / `B` / `1`〜`9` | フォルダのブックマーク: 一覧 / いまのフォルダを加える / 1〜9 番目へ移る（[wfiler](https://github.com/tkaw/wfiler) と同じ） |
| `?` / `F1` | すべてのキーを出す |
| `q` / `Esc` | 終了 |

キーはすべて設定ファイルで変えられ、ヘルプ画面にはいつも今効いているキーが出ます。

wviewer が何をするかは **[仕様書](docs/SPEC.ja.md)** に詳しく書いています。すべての形式、TUI と GUI のすべてのキー、
すべての設定と既定値、書き込むファイル、限界です。たとえば:

- [キー](docs/SPEC.ja.md#キー): [TUI](docs/SPEC.ja.md#key-2-tui-のキー)、[GUI](docs/SPEC.ja.md#key-3-gui-のキー)、[キーの変え方](docs/SPEC.ja.md#key-1-キーの書き方と変え方)
- [形式](docs/SPEC.ja.md#形式): [見分け方](docs/SPEC.ja.md#fmt-1-形式とその見分け方)、
  [画像](docs/SPEC.ja.md#fmt-3-画像)、[ソースコードの色付け](docs/SPEC.ja.md#fmt-4-ソースコードの色付け)、[大きなファイル](docs/SPEC.ja.md#fmt-5-大きなファイル)
- [フォルダのブックマーク](docs/SPEC.ja.md#nav-2-フォルダのブックマーク)、[続きから読む](docs/SPEC.ja.md#nav-3-続きから読む)、[最近見たファイル](docs/SPEC.ja.md#nav-4-最近見たファイル)
- [文書内の検索](docs/SPEC.ja.md#find-1-文書内の検索)と[横断検索](docs/SPEC.ja.md#find-2-横断検索)
- [日本語の表示幅](docs/SPEC.ja.md#scr-4-日本語の表示幅)、[言語](docs/SPEC.ja.md#scr-2-言語)
- [名前と本文の安全な表示](docs/SPEC.ja.md#safe-1-名前と本文を安全に表示する)、[Web へのリンク](docs/SPEC.ja.md#safe-2-web-へのリンク)
- [設定項目](docs/SPEC.ja.md#cfg-2-設定項目)、[書き込むファイル](docs/SPEC.ja.md#cfg-3-wviewer-が読み書きするファイル)、[限界](docs/SPEC.ja.md#lim-1-限界と決まった値)

### GUI 版

`wviewer --gui`（または `-g`）で、同じ読み込み・検索・キーをウィンドウで使えます。

- PDF はページの見た目どおりに描き、拡大縮小と見開き（左右の入れ替えも）ができます（[GUI-2](docs/SPEC.ja.md#gui-2-pdf-のページ表示)）。
- HTML と EPUB は OS に入っているブラウザのエンジンで見た目どおりに表示します。ただしページの中のスクリプトは動かさず、
  Web からは何も読み込みません（[GUI-3](docs/SPEC.ja.md#gui-3-html-の表示)、[GUI-4](docs/SPEC.ja.md#gui-4-epub-の表示)）。
  Web のリンクは本当の行き先を見せ、ブラウザを開く前に確かめます。
- 罫線つきの表、折り返し、`+` / `-` での拡大縮小（HTML と EPUB も）、長く読む時に `{` / `}` でウィンドウを暗くする機能、文字の選択とコピー、ドラッグ・アンド・ドロップ（[GUI-1](docs/SPEC.ja.md#gui-1-ウィンドウ)）。
- Linux で HTML を表示するには WebKitGTK（`libwebkit2gtk-4.1-0`）が要り、なければ文字で表示します。Wayland の
  デスクトップでは XWayland で動きます。

## 設定ファイル

設定ファイルがなくても動きます。何かを変えたい時は `~/.config/wviewer/config.toml`
（Windows は `%APPDATA%\wviewer\config.toml`、環境変数 `WVIEWER_CONFIG` で場所を指定可）に書きます。
`wviewer --help` で実際に読む場所を確かめられます。変えたい項目だけを書けば十分で、
全項目と説明は `wviewer --print-config` で出せます。たとえば:

```toml
[display]
layout = "single"        # 起動時に 1 画面で開く
show_hidden = true       # . で始まるファイルも出す
ambiguous_wide = true    # ○ ※ ─ を全角で描く端末向け
language = "ja"          # 画面の言語: auto / en / ja

[colors]
border_focused = "#ff8800"

[keys]
page_up = ["b", "PageUp"]   # less のように b で戻す（ブックマークは別のキーに）
bookmarks = "m"
```

書き間違いは起動時にステータス行で知らせます。ほかの利用者が書き換えられる設定ファイルと、1 MiB を超えるものは使わず、
既定値で動いて理由を出します。
すべての設定と既定値は [CFG-2](docs/SPEC.ja.md#cfg-2-設定項目)、wviewer が書き込むファイル（ブックマーク、読んだ位置、最近見たファイル）は
[CFG-3](docs/SPEC.ja.md#cfg-3-wviewer-が読み書きするファイル) にあります。

## 構成

```
src/
  main.rs          コマンドライン（--gui、--dump、--grep、--print-config、--install-desktop）
  loader/          形式ごとの読み込み: テキスト、CSV / TSV / Excel（table.rs）、Word と PowerPoint（ooxml.rs）、
                   PDF、EPUB、Markdown。中身による判定（detect.rs）と細工したファイルへの上限（limits.rs）
  document.rs      すべての形式が使う文書のモデル。width.rs: 表示幅
  loading.rs       裏のスレッドでの読み込み。preview_cache.rs は最近のプレビューを残す
  app.rs, ui.rs    TUI の状態とキーの扱い、描画（ratatui）
  images.rs        端末での画像。syntax.rs: ソースコードの色付け（syntect）
  grep.rs          横断検索（TUI、GUI、--grep）
  config.rs        設定ファイルとキーの割り当て（default_config.toml が既定値で --print-config の中身）
  help.rs          ヘルプ画面。lang.rs: 英語か日本語か
  bookmarks.rs, positions.rs, recent.rs, private.rs   保存する状態。自分だけが読めるように書き、信頼を確かめる
  sanitize.rs      制御文字や見えない文字の代わりの記号。tempdir.rs: 自分だけの一時フォルダ
  desktop.rs       Linux の .desktop の登録
  gui/             GUI（egui）: view.rs は配置、math.rs は数式（RaTeX）、pdf*.rs は PDF のページ（pdfium）、html.rs と webkit.rs は HTML（WebView）、
                   epub_view.rs、bookmarks_view.rs、recent_view.rs、worker.rs
assets/            アイコンと TOML の構文定義。syntaxes.packdump は scripts/gen-syntaxes で作る
scripts/           bench.py（速さとメモリ）、gen-syntaxes、render-icon.js
tests/fixtures/    テスト用のファイルと、それを作ったスクリプト
```

なぜこう分けたか、各対策の背景にある安全方針、主な決定は [docs/DESIGN.ja.md](docs/DESIGN.ja.md) にあります。
どのテストがどの安全対策を守るか、リリース前に手で何を確かめるかは [docs/TESTING.ja.md](docs/TESTING.ja.md) に、
リリースごとに確かめたことは [docs/test-records/](docs/test-records/) にあります。
wviewer が形式ごと・キーごと・設定ごとに何をするかは [docs/SPEC.ja.md](docs/SPEC.ja.md) にあります。
コードと一緒に直してください。いつ何を直すかは [CONTRIBUTING.ja.md](CONTRIBUTING.ja.md) にあります。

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

### 依存関係の点検

CI は push のたびと毎週 1 度、[cargo-deny](https://github.com/EmbarkStudios/cargo-deny) を実行します（規則は `deny.toml`）。
既知の脆弱性や保守の終わった依存関係（RustSec）、`deny.toml` にないライセンス、crates.io 以外から来たクレートがあると失敗します。
手元では `cargo install --locked cargo-deny` と `cargo deny check` で実行できます。ワークフローの GitHub Actions は
コミットの SHA で固定し、Dependabot がそれとクレートを更新するプルリクエストを作ります。

### リリースの作り方

1. `Cargo.toml` の `version` を決め（例: `0.2.0`）、`cargo build` で `Cargo.lock` を合わせ、
   [CHANGELOG.md](CHANGELOG.md) と [CHANGELOG.ja.md](CHANGELOG.ja.md) の「Unreleased」の節を `## 0.2.0` に変えて、
   `main` にマージします。この節がリリースの本文になり、どちらかのファイルに節がなければリリースのワークフローは止まります。
2. マージしたコミットにタグを付けて push します。
   ```sh
   git tag v0.2.0
   git push origin v0.2.0
   ```
3. GitHub Actions が各 OS 向けのバイナリを作り、`SHA256SUMS.txt` と署名つきのビルド来歴（provenance）を付けて、
   Release を**下書き**で作ります。
4. 手動確認をしてその版のテストの記録を書き（[TESTING.ja.md](docs/TESTING.ja.md#テストの記録)）、
   GitHub の Releases の画面で「Publish release」を押して公開します。

取ったファイルは次のように確かめられます。

```sh
sha256sum -c --ignore-missing SHA256SUMS.txt
# GitHub Actions で作られたことも確かめられる（provenance）
gh attestation verify wviewer-v0.2.0-x86_64-unknown-linux-musl.tar.gz --repo tkaw/wviewer
```

## このプロジェクトの作り方

wviewer のコードは [Claude Code](https://claude.com/claude-code)（Anthropic の生成 AI によるコーディングツール）で生成しています。
機能や方針の判断、動作確認、変更のマージはメンテナが行っています。Claude と書いたコミットには
`Co-Authored-By` の行でそう書いています。

## セキュリティ

脆弱性の報告は [SECURITY.md](SECURITY.md#セキュリティポリシー) を見てください。安全の方針と対策の一覧は [docs/DESIGN.ja.md](docs/DESIGN.ja.md#セキュリティ方針) にあります。

## ライセンス

[MIT License](LICENSE) です。

ソースコードの色付けに使う言語の定義は [sublimehq/Packages](https://github.com/sublimehq/Packages) のものです
（syntect に同梱のもの。「複製・使用・改変・販売・配布を許諾する」という緩いライセンスです）。

GUI 版で数式に使うフォントは [KaTeX](https://github.com/KaTeX/KaTeX) のものです（SIL Open Font License 1.1）。

GUI 版の配布物に同梱している pdfium（[bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries)）は、
それ自身のライセンスに従います（同梱の `LICENSE-pdfium.txt` を見てください）。
