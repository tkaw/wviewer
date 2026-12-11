# Security policy

**English** | [日本語](#セキュリティポリシー)

## Reporting a vulnerability

Please do not open a public issue for a security problem. Report it privately on GitHub instead:
open the **Security** tab of this repository and choose **Report a vulnerability**. Only the maintainer can see the report.

Please include what you did, what happened and what you expected, the wviewer version (`wviewer --version`)
and your system (Windows, Linux distribution or macOS, with versions).
A file that shows the problem (or how to make one) helps most.

## What counts

wviewer is read-only and aims to be safe even when you open a document from a stranger.
Besides the usual bugs (memory safety, crashes on crafted files), these count as security problems:

- opening a document makes a program or a script in the page run;
- opening a document makes wviewer talk to the network (loading an image from the web and so on, except what is listed under [Deliberate limits](docs/DESIGN.md#deliberate-limits));
- a browser or another app opens, or a file is changed, without the user confirming it;
- characters in a file name or content can control the terminal display or disguise something as something else;
- a crafted file makes wviewer hang or use up memory or disk.

The design principles and the list of measures are in [docs/DESIGN.md](docs/DESIGN.md#safety-policy).

## Supported versions

Only the latest release gets security fixes.

---

# セキュリティポリシー

[English](#security-policy) | **日本語**

## 脆弱性の報告

セキュリティの問題は公開の Issue に書かないでください。GitHub で非公開で報告してください。
このリポジトリの **Security** タブを開き、**Report a vulnerability** を選びます。報告はメンテナだけが見られます。

何をして、何が起き、本来どうなるべきだったか、wviewer のバージョン（`wviewer --version`）、
お使いの環境（Windows、Linux のディストリビューション、macOS とそのバージョン）を書いてください。
問題が起きるファイル（またはその作り方）があると、いちばん助かります。

## 対象

wviewer は閲覧専用で、知らない人から届いた文書を開いても安全であることを目指しています。
ふつうの不具合（メモリ安全性、細工したファイルでのクラッシュ）に加えて、次のものもセキュリティの問題として扱います。

- 文書を開いただけで、プログラムやページの中のスクリプトが動くこと
- 文書を開いただけで、外と通信すること（Web 上の画像の読み込みなど。[意図した限界](docs/DESIGN.ja.md#意図した限界)に書いたものを除く）
- 利用者が確かめていないのに、ブラウザやほかのアプリが開くこと、ファイルが書き換えられること
- ファイル名や中身の文字で、端末の表示を操ったり、別のものに見せかけたりできること
- 細工したファイルで、固まったり、メモリやディスクを使い切ったりすること

設計の考え方と対策の一覧は [docs/DESIGN.ja.md](docs/DESIGN.ja.md#セキュリティ方針) にあります。

## サポートするバージョン

セキュリティ修正は最新のリリースにだけ行います。
