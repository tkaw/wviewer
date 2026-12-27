# wviewer 開発の手引き

[English](CONTRIBUTING.md) | **日本語**

このプロジェクトで作業するときの決まりを 1 か所にまとめたページです。準備の
しかた、プルリクエストの前に確かめること、どの変更でどの文書を直すか、キー操作の
足し方を書いています。リポジトリを変更するすべての人（将来のメンテナ、協力者、
リポジトリで作業する AI アシスタント）向けです（AI アシスタントは
[CLAUDE.md](CLAUDE.md) からここへ案内されます）。

脆弱性の報告は Issue やプルリクエストにせず、[SECURITY.md](SECURITY.md#セキュリティポリシー)
に従ってください。

## 目次

- [何がどこに書いてあるか](#何がどこに書いてあるか)
- [準備](#準備)
- [プルリクエストを出す前に](#プルリクエストを出す前に)
- [変更と一緒に直すもの](#変更と一緒に直すもの)
- [キー操作の足し方](#キー操作の足し方)
- [コードの書き方](#コードの書き方)
- [文書の書き方](#文書の書き方)
- [プルリクエストとコミット](#プルリクエストとコミット)
- [リリース](#リリース)
- [用語集](#用語集)

## 何がどこに書いてあるか

| 知りたいこと | 文書 |
|---|---|
| wviewer は何をするか（形式ごと・キーごと・設定ごと） | [docs/SPEC.ja.md](docs/SPEC.ja.md) |
| なぜこう作ったか。構成、安全方針、脅威と対策、過去の決定 | [docs/DESIGN.ja.md](docs/DESIGN.ja.md) |
| どのテストが何を守るか。リリース前に手で確かめること | [docs/TESTING.ja.md](docs/TESTING.ja.md) |
| リリースごとに何を確かめたか | [docs/test-records/](docs/test-records/) |
| リリースごとに何が変わったか | [CHANGELOG.ja.md](CHANGELOG.ja.md) |
| リリースの作り方、速さの測り方、どのモジュールが何をするか | [README.ja.md](README.ja.md) の「リリースの作り方」「速度の計測」「構成」 |
| すべての設定（説明つき） | [src/default_config.toml](src/default_config.toml)（`wviewer --print-config`） |

どの文書にも英語版が隣にあります（`*.md` と `*.ja.md`）。既定の設定ファイルと
SECURITY.md は 1 つのファイルに両方の言語を書いています。

## 準備

1. [rustup](https://rustup.rs/) で Rust（stable）を入れ、OS 用の C リンカも
   入れます。Linux でも WebKitGTK や GTK の開発用パッケージは要りません。
2. rustfmt と clippy が無ければ `rustup component add rustfmt clippy`。
3. 必要に応じて、依存関係の点検用に `cargo install --locked cargo-deny`、
   `scripts/bench.py` 用に Python 3 と tmux、テスト用のファイルを作り直すために
   Python 3 と `openpyxl`・`python-docx`・`python-pptx`・`reportlab`。
4. ビルドと起動: `cargo run --release -- DIR`（TUI）、
   `cargo run --release -- --gui DIR`（GUI）。デバッグビルドは大きなファイルで
   遅くなります。

自分の設定を変えずに別の設定ファイルを試すには、`WVIEWER_CONFIG` で指定します:
`WVIEWER_CONFIG=/tmp/wviewer-test.toml cargo run`。ブックマーク・位置・
最近見たファイルは、`WVIEWER_BOOKMARKS`・`WVIEWER_POSITIONS`・`WVIEWER_RECENT` で別の場所を指定しない限り、いつもの
場所に保存されます（[CFG-3](docs/SPEC.ja.md#cfg-3-wviewer-が読み書きするファイル)）。

## プルリクエストを出す前に

CI（[ci.yml](.github/workflows/ci.yml)）と同じものを実行します。テストは
Windows・Linux・macOS のすべてで通る必要があります。

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo clippy --all-targets --locked --no-default-features -- -D warnings
cargo clippy --all-targets --locked --no-default-features --features gui -- -D warnings
cargo test --locked
```

依存関係を変えたときは `cargo deny check` も実行します。行・表の行・ページごとに
動くコードを変えたときは、`scripts/bench.py` で musl 版も含めて測ります
（[速度の計測](README.ja.md#速度の計測)）。

CI を通すためにテストを飛ばす・無効にする・弱めることはしません。安全の
テストに `#[ignore]` を付けることもしません。

## 変更と一緒に直すもの

コードと**同じプルリクエスト**で、**英日両方**を直します。テストで検出
されるもの（*テスト* と記載）もありますが、それ以外は人が気を付けるしか
ありません。

| こういうとき | 直すもの |
|---|---|
| 機能・形式・キー・設定・既定値・限界を足す・変える | [SPEC.ja.md](docs/SPEC.ja.md) と SPEC.md、CHANGELOG.md と CHANGELOG.ja.md の「Unreleased」の節 |
| キー操作を足す | [キー操作の足し方](#キー操作の足し方)の手順 |
| 設定を足す | `src/default_config.toml`（英語、続けて日本語）（*テスト*: `default_config_file_matches_defaults`）、SPEC の CFG-2 の表 |
| モジュールを足す、読み込み・TUI・GUI の間で役割を動かす | [DESIGN.ja.md](docs/DESIGN.ja.md)（主要な仕組み）、README の「構成」 |
| 安全対策を足す・変える・外す | DESIGN（脅威と対策）、[TESTING.ja.md](docs/TESTING.ja.md#安全対策とそのテスト) の表、危ない場合を見つけるテストと普通のファイルを素通しするテスト |
| 後の変更でうっかり覆されやすい決定をする | DESIGN の決定の記録の末尾に行を足す（古い行は書き換えず、どの行を置き換えるかを書く） |
| 手動確認を足す・外す・★ を付け替える | TESTING と `docs/test-records/` の雛形 |
| 利用者に見せる文言を足す | 英語と日本語の両方（[lang.rs](src/lang.rs) の `tr!` / `pick`） |
| 速さ・メモリ・プログラムの大きさが目に見えて変わる | README の「速さと大きさ」の数字（測った日と測り方も） |
| インストールやリリースのしかたを変える | README（インストール、リリースの作り方） |

文書の ID は変えません。SPEC の節 ID（`NAV-2`、`CFG-2` など）と手動確認の
ID（`M-1` など）は振り直さず、再利用もしません。過去のテストの記録は
書き換えません。

## キー操作の足し方

キー操作とは、利用者が `[keys]` で割り当てられる `Key` の 1 つです。忘れやすい
箇所のほとんどはテストが教えてくれます。

1. **操作を定義する。** [app.rs](src/app.rs) の `Key` に項目を足し、
   [config.rs](src/config.rs) の `ACTIONS` に設定で使う名前（小文字と `_`、
   例: `rotate_left`）を、`KeyMap::default` に既定のキーを足します。ほかの操作が
   使っていないキーを選びます。
2. **既定の設定ファイル。** [default_config.toml](src/default_config.toml) の
   `[keys]` に、英語と日本語のコメント付きで行を足します。*テスト*:
   `default_config_file_matches_defaults`。
3. **TUI。** [app.rs](src/app.rs) の `App::on_key` で扱います。時間がかかり
   うる処理は（読み込みや横断検索と同じく）裏のスレッドで動かし、画面を
   待たせません。
4. **GUI。** [gui/mod.rs](src/gui/mod.rs) で扱います。GUI で使わない操作は
   そこで `false` を返します（`CycleImageProtocol` のように）。
5. **ヘルプ画面。** [help.rs](src/help.rs) のどれか 1 つのまとまりに、TUI 用と、
   GUI で使うなら GUI 用にも入れます。*テスト*:
   `every_configurable_action_is_listed_once`、
   `gui_help_lists_every_action_the_gui_uses`、
   `english_help_has_no_japanese`。
6. **仕様書。** SPEC.md と SPEC.ja.md の KEY-2 の表（GUI なら KEY-3 も）に
   行を足し、該当する節に機能を書きます。
7. **テスト。** `app.rs` の `tests` に流れのテストを、画面が変わるなら
   `ui.rs` に描画のテストを足します。
8. **変更履歴と手動確認。** 両方の CHANGELOG の「Unreleased」に 1 行。手で
   しか確かめられない部分があれば TESTING に手動確認を足します。

## コードの書き方

- **読み込みは描かない。** [src/loader/](src/loader/) の読み込みはファイルを
  `Document` にするだけで、TUI も GUI も知りません。2 つのフロントエンドが同じ
  `Document` を描きます。
- **安全を優先し、じゃまをしない。** ファイルを開く・展開する・表示する部分や、
  WebView にさせることを変える前に[原則](docs/DESIGN.ja.md#原則)を読みます。
  普通の文書が遅くなったり、質問が増えたりしてはいけません。
- **信用できない文字は `sanitize` を通す。** ファイルやファイル名から来て画面に
  出る文字は、[sanitize.rs](src/sanitize.rs) / `width::sanitize` を通します。
- **エラー。** ディスク・利用者・設定から来る値に `unwrap` を使わず、エラーは
  ステータス行かプレビューで見せます。
- **コメントと名前は英語。** 各モジュールの先頭に `//!` のコメントで、何の
  ためのものか、必要なら理由を書きます。
- **整形。** `cargo fmt` で整え、3 つの機能の組み合わせのどれでも clippy の
  警告をゼロにします。
- **テスト**はコードの隣の `#[cfg(test)] mod tests` に置き、振る舞いを文に
  した名前（`huge_images_are_not_decoded`）を付け、実行するマシンに左右
  されないようにします（[テストの足し方](docs/TESTING.ja.md#テストの足し方)）。
- **依存関係。** 本当に手間が省けるときだけ足します。`cargo deny check` を
  通る必要があります（ライセンスは [deny.toml](deny.toml) にあるもの、
  crates.io のものだけ）。できるだけ C コンパイラなしで静的な musl 版と ARM 版を
  ビルドでき、プログラムを大きくしすぎないものにします（README の「速さと
  大きさ」を参照）。

## 文書の書き方

- 英語は `NAME.md`、日本語は `NAME.ja.md` に書き、1 つのファイルに 2 つの
  言語を混ぜません。題の下の 1 行目で互いにリンクします（SECURITY.md、既定の
  設定ファイル、プルリクエストのひな形は短いので、1 つのファイルに両方を
  書いています）。
- 英日を揃えます。見出しは同じものを同じ順に、表の行数と箇条書きの数も
  同じにします。
- README には概要、速さと大きさ、インストール方法を書きます。動作の詳細は
  SPEC、理由は DESIGN、テストは TESTING に書きます。
- Rust や英語に詳しくない読み手にもわかるよう、平易に書きます。
- 見出しを変えたら、リンクが切れていないか確かめます。DESIGN の
  「意図した限界」（英語版は "Deliberate limits"）と「セキュリティ方針」
  （"Safety policy"）は名前を変えません（SECURITY.md と README からリンク
  されています）。

## プルリクエストとコミット

- 1 つのプルリクエストには 1 つの機能か修正だけを入れます。
  [プルリクエストのひな形](.github/pull_request_template.md)を埋めます。
- コミットの題は英語で、命令形で短く書きます
  （`Rotate images in 90° steps and honor EXIF orientation`）。
- `main` には、CI（`lint`、3 つの OS の `test`、`cargo deny`）を通った
  プルリクエストから変更を入れます。
- AI アシスタントと書いたコミットには `Co-Authored-By` の行でそう書きます。

## リリース

手順は [README.ja.md](README.ja.md#リリースの作り方) にあります。下書きを
公開する前に、[TESTING.ja.md](docs/TESTING.ja.md#テストの記録) のとおりに
その版のテストの記録を書きます。

## 用語集

| 用語 | 意味 |
|---|---|
| TUI / GUI | 端末で動く wviewer / ウィンドウで動く wviewer（`--gui`）。読み込みとキーは共通 |
| ペイン | ファイル一覧（左）かプレビュー（右）。キーの効く側を「フォーカス」と呼ぶ |
| プレビュー | 右側、または 1 画面の時に全体に出す文書 |
| 読み込み（loader） | 1 つの形式を `Document` に読むコード（`src/loader/`） |
| ページ | PDF のページ、ブックのシート、スライド、EPUB の章（`]` / `[`） |
| 横断検索 | `F` / `--grep`: フォルダ以下の全ファイルの表示される文字を探す（`grep.rs`） |
| 画像の表示方式 | 端末が画像を描く方法。Kitty、Sixel、iTerm2、文字ブロック |
| WebView | GUI が HTML と EPUB に使う OS のブラウザのエンジン（WebView2、WKWebView、WebKitGTK） |
| pdfium | GUI で PDF のページを描くライブラリ。プログラムの隣に置いて配る |
| 代わりの文字 | 制御文字や見えない文字の代わりに出す `␛` や `<U+202E>` などの記号 |
| 信頼の確認 | 設定のファイルは、ほかの利用者が変更できない場合だけ使う（`private.rs`） |
| musl | Linux の静的ビルドが使う C ライブラリ。メモリ確保が遅いので、行ごとに動く処理ではメモリを確保しない |
