use std::{env, fs, path::PathBuf};

const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "do", "dyn",
    "else", "enum", "extern", "false", "final", "fn", "for", "if", "impl", "in", "let", "loop",
    "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref", "return", "static",
    "struct", "trait", "true", "try", "type", "typeof", "unsafe", "unsized", "use", "virtual",
    "where", "while", "yield",
];

fn identifier(stem: &str) -> String {
    assert!(
        !stem.is_empty()
            && stem.chars().all(|character| character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || character == '_')
            && !stem.starts_with(|character: char| character.is_ascii_digit()),
        "shellsaver file names must be lowercase Rust identifiers: {stem}"
    );
    assert!(
        !matches!(stem, "crate" | "self" | "super"),
        "shellsaver file names cannot be Rust path keywords: {stem}"
    );
    if KEYWORDS.contains(&stem) {
        format!("r#{stem}")
    } else {
        stem.to_owned()
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src/shellsaver");
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let directory = manifest.join("src/shellsaver");
    let mut shellsavers: Vec<String> = fs::read_dir(&directory)
        .expect("read src/shellsaver")
        .map(|entry| entry.expect("read src/shellsaver entry").path())
        .filter(|path| path.is_file())
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?.strip_suffix(".rs")?.to_owned();
            (name != "mod" && !name.ends_with("_tests")).then_some(name)
        })
        .collect();
    shellsavers.sort();

    let mut source = String::new();
    for shellsaver in &shellsavers {
        let path = directory.join(format!("{shellsaver}.rs"));
        source.push_str(&format!(
            "#[path = {path:?}]\npub mod {};\n",
            identifier(shellsaver)
        ));
    }
    source.push_str("\npub const BUILTINS: &[Shellsaver] = &[\n");
    for shellsaver in &shellsavers {
        source.push_str(&format!("    {}::SHELLSAVER,\n", identifier(shellsaver)));
    }
    source.push_str("];\n");

    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("shellsavers.rs");
    fs::write(output, source).expect("write generated shellsaver table");
}
