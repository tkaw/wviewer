//! wviewer の `assets/syntaxes.packdump` を作り直す。
//!
//! syntect 5.3.0 の testdata/Packages（sublimehq/Packages の
//! fa6b8629c95041bf262d4c1dab95c456a0530122）を取ってきて、その場所を渡す:
//!
//! ```sh
//! git clone --depth 1 --branch v5.3.0 https://github.com/trishume/syntect
//! git -C syntect submodule update --init --depth 1 testdata/Packages
//! cargo run --release --manifest-path scripts/gen-syntaxes/Cargo.toml -- syntect/testdata/Packages
//! ```
//!
//! この道具では flate2 が miniz_oxide で圧縮するので、いま入っているファイル（wviewer の依存と同じ zlib-rs で
//! 圧縮した）とバイト列は少し違う。読み出した言語の一覧と定義は同じ。
//!
//! 言語を足す時は `SOURCES` に足し、wviewer の `src/syntax.rs` のテストも足す。
//! 他の定義を埋め込む言語（PHP が HTML を、HTML が JS・CSS を埋め込むなど）は、
//! 埋め込まれる側も入れておく（ない所は色が付かないだけ）。
//! TOML は sublimehq/Packages にないので、`assets/syntaxes/TOML.sublime-syntax` を自前で持つ。

use std::path::Path;

use syntect::parsing::{SyntaxDefinition, SyntaxSetBuilder};

const SOURCES: &[&str] = &[
    "Batch File/Batch File.sublime-syntax",
    "C#/C#.sublime-syntax",
    "C++/C.sublime-syntax",
    "C++/C++.sublime-syntax",
    "CSS/CSS.sublime-syntax",
    "Diff/Diff.sublime-syntax",
    "Go/Go.sublime-syntax",
    "HTML/HTML.sublime-syntax",
    "Java/Java.sublime-syntax",
    "Java/JavaDoc.sublime-syntax",
    "Java/JavaProperties.sublime-syntax",
    "JavaScript/JSON.sublime-syntax",
    "JavaScript/JavaScript.sublime-syntax",
    "JavaScript/Regular Expressions (JavaScript).sublime-syntax",
    "Lua/Lua.sublime-syntax",
    "Makefile/Makefile.sublime-syntax",
    "PHP/PHP Source.sublime-syntax",
    "PHP/PHP.sublime-syntax",
    "Perl/Perl.sublime-syntax",
    "Python/Python.sublime-syntax",
    "Python/Regular Expressions (Python).sublime-syntax",
    "Ruby/Ruby.sublime-syntax",
    "Rust/Rust.sublime-syntax",
    "SQL/SQL.sublime-syntax",
    "ShellScript/Bash.sublime-syntax",
    "ShellScript/Shell-Unix-Generic.sublime-syntax",
    "ShellScript/commands-builtin-shell-bash.sublime-syntax",
    "XML/XML.sublime-syntax",
    "YAML/YAML.sublime-syntax",
];

fn main() {
    let packages = std::env::args()
        .nth(1)
        .expect("sublimehq/Packages の場所を渡してください（src/main.rs の先頭を参照）");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files: Vec<_> = SOURCES.iter().map(|f| Path::new(&packages).join(f)).collect();
    files.push(repo.join("assets/syntaxes/TOML.sublime-syntax"));
    let mut builder = SyntaxSetBuilder::new();
    builder.add_plain_text_syntax();
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let def = SyntaxDefinition::load_from_str(&text, true, None)
            .unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        builder.add(def);
    }
    let set = builder.build();
    let out = repo.join("assets/syntaxes.packdump");
    std::fs::write(&out, syntect::dumps::dump_binary(&set)).unwrap();
    println!("{}: {} 言語", out.display(), set.syntaxes().len());
}
