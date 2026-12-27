# wviewer のテスト設計

[English](TESTING.md) | **日本語**

wviewer をどうテストするか。自動テストが何を確かめるか、どのテストがどの安全
対策を守るか、リリースの前に何を手で確かめるかを書きます。対策の考え方は
[DESIGN.ja.md](DESIGN.ja.md) に、期待する動きは仕様書
[SPEC.ja.md](SPEC.ja.md) にあり、以下ではその節の ID（`NAV-2` など）で
指します。

## 目次

- [方針](#方針)
- [テストの実行](#テストの実行)
- [自動テストの範囲](#自動テストの範囲)
- [安全対策とそのテスト](#安全対策とそのテスト)
- [リリース前の手動確認](#リリース前の手動確認)
- [テストの記録](#テストの記録)
- [テストの足し方](#テストの足し方)

## 方針

1. **画面ではなく中身をテストする。** 読み込み、文書のモデル、TUI の `App` は
   端末なしで動くので、直接テストします。`tests/fixtures` か一時フォルダの
   ファイルを読み、`App` にキーを送り、行・位置・ステータス行を確かめます。
   描画は ratatui の `TestBackend` で確かめます。GUI のウィンドウはテストでは
   開かず、キーの扱い、ヘルプ、配置の計算を関数としてテストします。
2. **安全対策には、対策を外すと失敗するテストを付ける**（テストで見えるもの
   は）。下の表にそれと、手動確認でしか確かめられない対策を挙げます。確認を
   弱める変更はそのテストも変えることになり、レビューで目に付きます。
3. **本物のファイルを使い、モックを使わない。** 本物の Office・PDF・EPUB
   （`tests/fixtures` と、それを作ったスクリプト）を読み、本物の権限を持つ
   一時フォルダに書きます。
4. **どの確認も両方の答えを試す。** 断るべきもの *と*、そのまま通すべき普通の
   ファイルの両方で試します（誤って騒ぐのも不具合です。DESIGN の最初の目標を
   参照）。
5. **両方の言語。** テストは既定で日本語で動きます（`cfg(test)`）。英語は
   `lang::with(Lang::En, ..)` で確かめます。
6. **どの OS でも同じテスト。** CI は Ubuntu・Windows・macOS で全テストを
   実行します。1 つの OS でしか動かないテストには `#[cfg(...)]` を付けます。
7. **仕様書が期待する動き。** 利用者に見えることのテストは
   [SPEC.ja.md](SPEC.ja.md) に書いたことを確かめ、その動きを変える時は同じ
   プルリクエストで仕様書も直します。

## テストの実行

```sh
cargo test                                  # 全テスト（約 130）
cargo test loader::                         # 1 つのモジュール
cargo test --no-default-features            # TUI だけの版（musl のリリースと同じ）
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo deny check                            # 依存関係（cargo-deny が要る）
```

| どこで | いつ | 何を |
|---|---|---|
| CI の `lint` ジョブ（[ci.yml](../.github/workflows/ci.yml)） | `main` への push とすべてのプルリクエスト | `cargo fmt --check`。clippy を既定の版、GUI なし（`--no-default-features`）、GUI ありで HTML なし（`--no-default-features --features gui`）で |
| CI の `test` ジョブ | `main` への push とすべてのプルリクエスト | `ubuntu-latest`・`windows-latest`・`macos-latest` で `cargo test --locked` |
| CI の `deny` ジョブ | push、プルリクエスト、毎週 | 既知の脆弱性、保守終了、ライセンス、出どころ |
| リリースのワークフロー（[release.yml](../.github/workflows/release.yml)） | `v*` のタグ | 両方の変更履歴にリリースの説明があること。7 つのターゲットを `--locked` でビルド（テストはしない） |
| 手で | リリースの前 | [手動確認](#リリース前の手動確認) |

速さは CI ではテストしません（マシンによって違いすぎるため）。行・表の行・
ページごとに動くコードを変えた時は `scripts/bench.py` で、musl 版でも測ります
（README の[速度の計測](../README.ja.md#速度の計測)を参照）。

## 自動テストの範囲

テストは各モジュールの `#[cfg(test)] mod tests` に、コードと並べて置きます。

| 範囲 | モジュール（テスト数） | 主な点 |
|---|---|---|
| TUI の流れ | `app.rs`（10） | 移動とプレビュー、画面の切り替えとスクロールの端、折り返す検索、ページ移動、横断検索からプレビューへ、ブックマークの追加・移動・名前の変更・並べ替え、最近見たファイルの一覧と開き直し、続きから読む、プレビューのキャッシュ、Shift_JIS |
| 描画（TUI） | `ui.rs`（11） | 2 画面と 1 画面、横スクロール時の全角文字、ファイルごとの横断検索の結果と下の方の結果、ブックマークの一覧、最近見たファイルの一覧、検索の印の下のソースコードの色、横スクロールする Excel、半ブロックの画像、ヘルプ |
| 読み込み | `loader/detect.rs`（2）、`text.rs`（5）、`markdown.rs`（5）、`table.rs`（6）、`ooxml.rs`（3）、`pdf.rs`（5）、`epub.rs`（3）、`limits.rs`（2）、`mod.rs`（1） | 中身による判定。UTF-8・BOM・Shift_JIS・EUC-JP・CRLF。Markdown の要素、数式、数式ではない値段。Shift_JIS の CSV、TSV、Excel の日付と流し読みのシート。Word と PowerPoint の構造。日本語の CID フォントの PDF、手早い最初のページ、取り消し、壊れた PDF。EPUB の章、展開、DRM。ZIP 爆弾。大きなテキストは頭から |
| 文書のモデル | `document.rs`（9）、`width.rs`（5） | 行とページ、表示幅での表の列、セルの中の折り返し、タブ、全角文字と結合文字の切り詰めとそろえ |
| ソースコードの色 | `syntax.rs`（7） | 名前・拡張子・1 行目での言語の選択。かたまりをまたぐ状態。大きなファイルと長い行は色なし |
| 画像 | `images.rs`（6） | EXIF の向き、回転、拡大しない合わせ方、巨大な画像と壊れた画像 |
| 横断検索 | `grep.rs`（3） | 大文字小文字、抜き出し、取り出した文字を順に |
| 設定・ヘルプ・言語 | `config.rs`（10）、`help.rs`（8）、`lang.rs`（2） | 既定の設定ファイルが既定値と一致する。キーの書き方、利用者のキーが既定を置き換える。誤りは既定値へ。ヘルプはどの操作も 1 度ずつ今のキーで出し、英語のヘルプに日本語がない。ロケール |
| 保存するファイル | `bookmarks.rs`（6）、`positions.rs`（2）、`recent.rs`（5）、`private.rs`（3）、`tempdir.rs`（1）、`preview_cache.rs`（2） | 手で直せるブックマーク、悪い項目を断る、ほかの人が変えられるファイルを使わない。位置の合わせ込みと壊れた行の読み飛ばし。最近見たファイルは一定時間の後だけ、合わせ込み、上限、ファイルを消すと空になる。自分だけが読める書き込み、読む量の上限。新しい自分だけの一時フォルダ。キャッシュの読み直し |
| 安全な文字 | `sanitize.rs`（2） | 偽装は見えるように、普通の文字はそのまま |
| GUI | `gui/mod.rs`（13）、`gui/html.rs`（7）、`gui/view.rs`（3）、`gui/math.rs`（6）、`gui/pdf_layout.rs`（6）、`gui/recent_view.rs`（1） | キーとヘルプが設定に従う、回転、画像を大きくしない、設定ファイルの警告をステータス欄に出す、枠をダイアログより下に描く。移動は手元のファイルだけ、リンク、URL のエスケープ、X11 / Wayland の選択。行番号が TUI と同じ、検索。数式の配置、読めない式は元の文字のまま、コピーは元の文字。PDF のどのページが組になるか、左右の入れ替え、位置を保つ。最近見たファイルの一覧と開き直し |
| デスクトップの登録 | `desktop.rs`（2） | `Exec=` のクォート、アイコンとクラス |

数はこの文書を書いた時のテストの数です。今の一覧は `cargo test -- --list` で
出せます。

## 安全対策とそのテスト

ここに挙げたテストが失敗したら、守りが壊れています。DESIGN.ja.md に決定を
記録せずに、期待する結果を変えてはいけません。自動テストのない対策は、表に
書いた手動確認で確かめます。テストを足してもらえると助かります。

| 対策（DESIGN.ja.md） | テスト | 手動確認 |
|---|---|---|
| ページのスクリプトを動かさない（HTML、EPUB） | なし（WebView が要る） | M-5 |
| ページから外へ通信しない | なし（WebView が要る） | M-5 |
| 移れるのは手元のファイルと空白のページだけ | `gui::html::tests::navigation_stays_on_local_files`、`links_are_parsed`、`file_urls_are_percent_encoded` | M-5 |
| Web のリンクは、既定が「開かない」の確認の後でだけ開く | なし | M-6 |
| EPUB は新しい自分だけのフォルダに展開し、`..` や絶対パスの名前は飛ばす | `tempdir::tests::dirs_are_new_and_private`、`loader::epub::tests::extracts_for_the_gui` | M-10 |
| ZIP 爆弾 | `loader::limits::tests::zip_bombs_are_refused`、`reads_stop_at_the_limit` | |
| 巨大な大きさを名乗る画像 | `images::tests::huge_images_are_not_decoded`、`undecodable_images_are_skipped` | |
| 壊れたファイルはエラーにし、落ちない | `loader::pdf::tests::broken_pdf_is_an_error_not_a_crash`、`loader::epub::tests::drm_protected_books_are_refused`、`loader::text::tests::garbage_falls_back_to_lossy_utf8` | |
| パイプやデバイスを開かない | なし | M-14 |
| 横断検索はディスクの外に出ず、フォルダへのリンクをたどらない | なし | M-15 |
| 名前と本文を安全に表示する | `sanitize::tests::disguises_are_made_visible`、`ordinary_text_is_left_alone`、`document::tests::single_paragraph_is_kept_as_is_unless_it_needs_sanitizing` | M-4 |
| ほかの人が変えられる設定ファイルは使わない | `private::tests::others_must_not_be_able_to_change_settings`（Unix）、`config::tests::syntax_errors_fall_back_to_defaults`、`gui::tests::config_warnings_are_shown_in_the_status_bar` | M-7 |
| ブックマーク: 同じ確認、悪い項目は断る | `bookmarks::tests::untrusted_file_is_not_used`、`rejects_bad_entries`、`reads_hand_edits_and_keeps_tilde` | M-11 |
| 最近見たファイル: 同じ確認、悪い行は読み飛ばす | `recent::tests::history_others_can_change_is_neither_used_nor_overwritten`、`bad_lines_are_skipped` | M-28 |
| 巨大な設定・状態のファイルは読まない | `private::tests::reads_are_capped` | |
| 色付けが画面を止めない | `syntax::tests::large_files_and_long_lines_are_left_plain` | |
| 細工した数式で固まらず、落ちず、文字を隠さない | `gui::math::tests::formulas_that_cannot_be_shown_stay_as_source` | |
| ブックマークと位置、最近見たファイルは自分だけのもの | `private::tests::writes_are_private`（Unix）、`positions::tests::positions_round_trip_and_merge` | |
| サプライチェーン | CI の `deny` ジョブ。Actions を SHA で固定（人がレビューで確かめる） | M-23 |

## リリース前の手動確認

CI ではテストできないものがあります。WebView、本物の端末とその画像の方式、
デスクトップ、リリースの配布物そのものです。下書きのリリースの配布物でこの
一覧を確かめます。各確認には [テストの記録](#テストの記録) から指すための ID
（`M-1` など）があり、振り直しも再利用もしません。★ の付いたものはリリースの
たびに、ほかのものは前のリリースから関係するコードが変わった時に行います。

### すべての OS

- [ ] **M-1** ★ [START-1](SPEC.ja.md#start-1-コマンドライン) `wviewer --version` が新しい版を出す。
- [ ] **M-2** ★ [FMT-5](SPEC.ja.md#fmt-5-大きなファイル) 100 MB のテキストと 40 MB の CSV で、最初の画面がすぐ出て、残りを
      読む間もスクロールできる。
- [ ] **M-3** ★ [FMT-1](SPEC.ja.md#fmt-1-形式とその見分け方) `tests/fixtures` のファイル（Word、Excel、PowerPoint、PDF）と、EPUB、
      Markdown、CSV が TUI と GUI で開ける。
- [ ] **M-4** ★ [SAFE-1](SPEC.ja.md#safe-1-名前と本文を安全に表示する) エスケープシーケンスを含む名前のファイル（Linux・macOS で
      `touch "$(printf 'a\033[2Jb')"` で作る）が `␛` と赤い `!` で出て、
      画面が消えない。
- [ ] **M-5** ★ [GUI-3](SPEC.ja.md#gui-3-html-の表示) GUI で、ページの文字を書き換える `<script>` と
      `http://127.0.0.1:8000/` の `<img>`（`python3 -m http.server` で配る）を
      含む HTML を開く: 文字は変わらず、サーバーに要求が来ない。Web のページへの
      `<meta http-equiv="refresh">` でも移らない。
- [ ] **M-6** ★ [SAFE-2](SPEC.ja.md#safe-2-web-へのリンク) そのページの Web のリンクをクリックすると URL を見せて確かめる。
      `Enter` と `Esc` ではブラウザが開かず、`Y` で開く。
- [ ] **M-7** ★ [CFG-1](SPEC.ja.md#cfg-1-設定ファイルの読み方) ほかの利用者が書き込める設定ファイルは、メッセージを出して
      使わない。TUI と GUI の両方で（Linux: `chmod o+w config.toml`）。
- [ ] **M-8** ★ [SCR-2](SPEC.ja.md#scr-2-言語) `language = "ja"` / `"en"` で、ステータス行・ヘルプ・GUI の表示が
      すべてその言語になる。
- [ ] **M-9** [GUI-2](SPEC.ja.md#gui-2-pdf-のページ表示) GUI で PDF がページとして描かれ、拡大縮小・`P`・検索の色付けが効く。
- [ ] **M-10** [GUI-4](SPEC.ja.md#gui-4-epub-の表示) GUI で EPUB の章が出て、目次とリンクが効き、終わった後に一時
      フォルダが残っていない。
- [ ] **M-11** [NAV-2](SPEC.ja.md#nav-2-フォルダのブックマーク) TUI で加えたブックマークが GUI に出る。`bookmarks.toml` を手で
      直した後に別のブックマークを加えても、直した分が残る。
- [ ] **M-12** [NAV-3](SPEC.ja.md#nav-3-続きから読む) ファイルと、GUI のページ表示の PDF が、離れた所から開き直される。
- [ ] **M-13** [FMT-3](SPEC.ja.md#fmt-3-画像) Kitty・Sixel・iTerm2 の端末で画像が出て、ほかでは文字ブロックで出る。
      `i` で切り替わり、`r` / `R` で回る。
- [ ] **M-14** [FMT-1](SPEC.ja.md#fmt-1-形式とその見分け方) 一覧で FIFO（`mkfifo p`）を選んでも固まらない（Linux、macOS）。
- [ ] **M-15** [FIND-2](SPEC.ja.md#find-2-横断検索) `/` から `F` で検索しても、`/proc`・`/sys`・つないだ USB メモリや
      ネットワークの共有に入らない（Linux）。
- [ ] **M-25** [GUI-1](SPEC.ja.md#gui-1-ウィンドウ) GUI で `{` / `}` を押すと、一覧・テキスト・画像・PDF のページ・
      HTML と EPUB のページが同じように暗く / 明るくなる。ページをクリックした
      後も、別の章に移った後も同じ。暗くしたまま開いたページは、読み込みが終わると
      暗くなる（Windows、macOS、Linux）。
- [ ] **M-26** [FMT-6](SPEC.ja.md#fmt-6-markdown-の数式) GUI で、文中・独立した行・表の中に数式のある Markdown が、暗い
      配色と明るい配色のどちらでも、どの拡大率でも読め、文字の行とそろって
      いる。行をコピーすると LaTeX の元の文字になる。
- [ ] **M-27** [GUI-2](SPEC.ja.md#gui-2-pdf-のページ表示) GUI で、`D` で PDF が見開きになり、`X` で左右が入れ替わり、`C` で
      組が 1 ページずれる。そのたびに、また拡大縮小の後も、読んでいたページが
      見えている。`Space` で 1 見開き進み、検索の色付けと開き直した時の位置が
      正しいページになる。
- [ ] **M-28** [NAV-4](SPEC.ja.md#nav-4-最近見たファイル) TUI で 10 秒表示したファイルが GUI の「最近」タブに出て、逆も
      同じ。すぐ通り過ぎたファイルは出ない。`o` と `Enter` で前のファイルに戻る。
      `recent.txt` は自分だけが読める（Linux、macOS）。

### Windows

- [ ] **M-16** ★ Windows Terminal と従来のコンソール（conhost）で、枠が描かれ、
      日本語がそろう。
- [ ] **M-17** ★ zip の GUI で PDF のページ（同梱の `pdfium.dll`）と HTML（WebView2）が
      出る。

### Linux

- [ ] **M-18** ★ 静的リンクの musl 版が、CI と違うディストリビューションで動く。
- [ ] **M-19** ★ glibc の GUI 版が Ubuntu 24.04 で PDF のページと HTML（WebKitGTK）を
      出す。Wayland のデスクトップでも（XWayland で）出て、`WVIEWER_WAYLAND=1`
      では HTML を文字で出す。
- [ ] **M-20** [GUI-5](SPEC.ja.md#gui-5-linux-のアイコン) `wviewer --install-desktop` の後、GNOME のドックにアイコンが出る。

### macOS

- [ ] **M-21** ★ リリースの配布物が README に書いたとおりに動き（quarantine の印を
      外す）、GUI で PDF のページと HTML が出る。
- [ ] **M-22** Terminal.app と iTerm2 で、色、日本語、iTerm2 での画像。

### リリースのファイル

- [ ] **M-23** ★ `SHA256SUMS.txt` がダウンロードした配布物と合い、そのうち 1 つで
      `gh attestation verify` が通る
      （[リリースの作り方](../README.ja.md#リリースの作り方)）。
- [ ] **M-24** ★ 下書きの本文がこの版の変更履歴の節（英語と日本語）で、リンクが
      効く。

## テストの記録

リリースごとに実際に確かめたことは [docs/test-records/](test-records/) に
残します。版ごとに英語と日本語で 1 つずつ（`v0.2.0.md` と `v0.2.0.ja.md`）、
[TEMPLATE.ja.md](test-records/TEMPLATE.ja.md) から作ります。記録には見た
ことだけを書きます。行わなかった確認は「未実施」と書き、通ったように見せ
ません。

1. リリースのワークフローが下書きのリリースを作ったら、雛形を
   `v<版>.md` / `v<版>.ja.md` に写します。
2. 自動の部分を実行結果から埋めます。コミット、そのコミットの CI と
   リリースの実行へのリンク、各ジョブの結果、`cargo test` のログにある
   テストの数です。
3. ★ の手動確認と、関係する所が変わったほかの `M-` の確認を行います。結果の
   欄には `OK`、`NG`（何が起きたか）、`未実施`、`対象外`（その OS が手元に
   ない）のどれかを、使った OS と端末とともに書きます。
4. 下書きを公開する前に、記録を `main` へのプルリクエストにします。`NG` が
   あれば、直すか、変更履歴に既知の問題として書くまでリリースしません。

手動確認を足す・外す・★ を付け替える時は、同じプルリクエストで雛形も直します。
過去の記録は後から書き換えません。

## テストの足し方

- 変えたファイルの `tests` モジュールに置きます。利用者に見える TUI の流れは
  `app.rs` のテストに、描画の細部は `ui.rs` に置きます。
- 振る舞いを文にした名前（`huge_images_are_not_decoded`）を付け、失敗した時に
  それだけで何が起きたかわかるようにします。
- 安全対策には、悪い場合を見つけるテスト *と* 普通のファイルを素通しする
  テストの両方を足し、上の表に行を足します（英日とも）。
- テスト用のファイルはテストの中で作るか、作るスクリプトと一緒に小さなものを
  `tests/fixtures` に足します。
- OS の機能が要るテストには `#[cfg(...)]` を付けます。その機能のないマシンで
  失敗させたり、CI を通すために安全のテストに `#[ignore]` を付けたりしません。
- 手でしか確かめられないものは、[SPEC.ja.md](SPEC.ja.md) の節の ID を付けて
  手動確認の一覧に足します。
