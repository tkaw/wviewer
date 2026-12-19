## Summary / 概要

<!-- What changes and why. / 何をなぜ変えるか。 -->

## Checks / 確認

<!-- How it was tested (systems, TUI / GUI, manual checks). / どう確かめたか（OS、TUI / GUI、手で確かめたこと）。 -->

## Documents updated with the code / コードと一緒に直した文書

<!--
Tick what applies, in both languages. Leave the rest unticked.
See CONTRIBUTING.md, "What to update with a change".
当てはまるものに印を付けます（英日とも）。当てはまらないものは空欄のまま。
CONTRIBUTING.ja.md の「変更と一緒に直すもの」を参照。
-->

- [ ] SPEC (feature, format, key, setting, default or limit / 機能・形式・キー・設定・既定値・限界)
- [ ] CHANGELOG "Unreleased" (user-visible change / 利用者に見える変更)
- [ ] `src/default_config.toml` (new setting or key action / 新しい設定・キー操作)
- [ ] Help screen `src/help.rs` (new key action / 新しいキー操作)
- [ ] DESIGN (new module, safety measure or decision / モジュール・安全対策・決定)
- [ ] TESTING (safety measure → test table, manual checks / 安全対策とテストの表、手動確認)
- [ ] Test record template (manual check added or ★ changed / 手動確認の追加・★ の変更)
- [ ] README (install, release, speed and size, project layout / インストール・リリース・速さと大きさ・構成)
- [ ] Nothing to update (internal change only) / 直す文書なし（内部の変更のみ）

## Before merging / マージ前に

- [ ] `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings` (also `--no-default-features` and `--no-default-features --features gui`), `cargo test --locked`
- [ ] `cargo deny check` (dependencies changed / 依存関係を変えたとき)
- [ ] `scripts/bench.py` before and after (code that runs per line, row or page / 行・表の行・ページごとに動くコードを変えたとき)
