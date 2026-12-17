//! Rebuilds wviewer's `assets/syntaxes.packdump`.
//!
//! Fetch testdata/Packages of syntect 5.3.0 (sublimehq/Packages at
//! fa6b8629c95041bf262d4c1dab95c456a0530122) and pass its location:
//!
//! ```sh
//! git clone --depth 1 --branch v5.3.0 https://github.com/trishume/syntect
//! git -C syntect submodule update --init --depth 1 testdata/Packages
//! cargo run --release --manifest-path scripts/gen-syntaxes/Cargo.toml -- syntect/testdata/Packages
//! ```
//!
//! This tool's flate2 compresses with miniz_oxide, so the bytes differ slightly from the checked-in file
//! (compressed with zlib-rs, as wviewer's dependencies do). The list of languages and the definitions read back are the same.
//!
//! To add a language, add it to `SOURCES` and add a test in wviewer's `src/syntax.rs`.
//! For languages that embed other definitions (PHP embeds HTML, HTML embeds JS and CSS, and so on),
//! include the embedded ones too (where one is missing, that part is simply not colored).
//! TOML is not in sublimehq/Packages, so we keep our own `assets/syntaxes/TOML.sublime-syntax`.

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
