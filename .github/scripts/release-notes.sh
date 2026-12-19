#!/usr/bin/env bash
# Print the GitHub release text for a version: its section of CHANGELOG.md,
# then its section of CHANGELOG.ja.md, then how to check the downloads.
#
#   release-notes.sh VERSION REPO
#
# VERSION is without the "v" (0.1.0), REPO is owner/name (tkaw/wviewer).
# Fails when either changelog has no "## VERSION" section, so a release
# cannot be made without its notes.
set -euo pipefail

version=$1
repo=$2

section() {
  # The lines after "## VERSION" up to the next "## " heading, without the
  # blank lines at either end.
  local text
  text=$(awk -v h="## $version" '
    $0 == h { on = 1; next }
    on && /^## / { exit }
    on { print }
  ' "$1" | sed -e '/./,$!d')
  text=$(printf '%s\n' "$text" | sed -e ':a' -e '/^\n*$/{$d;N;ba' -e '}')
  if [ -z "$text" ]; then
    echo "$1 has no \"## $version\" section" >&2
    exit 1
  fi
  printf '%s\n' "$text"
}

en=$(section CHANGELOG.md)
ja=$(section CHANGELOG.ja.md)

cat <<NOTES
$en

Install: see [Install](https://github.com/$repo#install) in the README.
Check a download against \`SHA256SUMS.txt\`, or its provenance with
\`gh attestation verify FILE --repo $repo\`.

---

## 日本語

$ja

インストール方法は README の[インストール](https://github.com/$repo/blob/main/README.ja.md#インストール)をご覧ください。
ダウンロードしたファイルは \`SHA256SUMS.txt\` で、またはビルド来歴を
\`gh attestation verify ファイル --repo $repo\` で確かめられます。
NOTES
