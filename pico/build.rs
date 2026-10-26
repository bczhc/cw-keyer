//! This build script copies the `memory.x` file from the crate root into
//! a directory where the linker can always find it at build time.
//! For many projects this is optional, as the linker always searches the
//! project root directory -- wherever `Cargo.toml` is. However, if you
//! are using a workspace or have a more complicated build setup, this
//! build script becomes required. Additionally, by requesting that
//! Cargo re-run the build script whenever `memory.x` is changed,
//! updating `memory.x` ensures a rebuild of the application with the
//! new memory settings.
//!
//! It also converts the user macros in `macros.txt` into morse code using
//! the character mapping in `code.txt`, and emits them as a `MACRO_CODE`
//! array for `src/bin/pico-keyer.rs`.

use std::collections::HashMap;
use std::env;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

fn main() {
    // Put `memory.x` in our output directory and ensure it's
    // on the linker search path.
    let out = &PathBuf::from(env::var_os("OUT_DIR").unwrap());
    File::create(out.join("memory.x"))
        .unwrap()
        .write_all(include_bytes!("memory.x"))
        .unwrap();
    println!("cargo:rustc-link-search={}", out.display());

    // By default, Cargo will re-run a build script whenever
    // any file in the project changes. By specifying `memory.x`
    // here, we ensure the build script is only re-run when
    // `memory.x` is changed.
    println!("cargo:rerun-if-changed=memory.x");

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    generate_macro_code(&manifest_dir, out);
}

/// Build the `char -> morse` mapping from `code.txt` (one `CHAR MORSE` pair
/// per line).
fn build_morse_map(path: &Path) -> HashMap<char, String> {
    let text = std::fs::read_to_string(path).unwrap();
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(ch), Some(morse)) = (parts.next(), parts.next()) else {
            continue;
        };
        if let Some(ch) = ch.chars().next() {
            map.insert(ch, morse.to_string());
        }
    }
    map
}

/// Convert one macro line into the `.`/`-`/` `/`/` code understood by
/// `keyer_lib::player::Player`. Characters are separated by a space, words by
/// a `/`.
fn macro_to_morse(line: &str, map: &HashMap<char, String>) -> String {
    let mut words: Vec<String> = Vec::new();
    for word in line.split_whitespace() {
        let mut chars: Vec<String> = Vec::new();
        for ch in word.chars() {
            if let Some(morse) = map.get(&ch.to_ascii_uppercase()) {
                chars.push(morse.clone());
            }
        }
        if !chars.is_empty() {
            words.push(chars.join(" "));
        }
    }
    words.join("/")
}

/// Read `macros.txt` and write `macros.rs` with a `MACRO_CODE: [&str; 3]`
/// array (one entry per button: btn1 -> line 1, btn2 -> line 2, btn3 -> line 3).
fn generate_macro_code(manifest_dir: &Path, out: &Path) {
    let code_path = manifest_dir.join("code.txt");
    let macros_path = manifest_dir.join("macros.txt");

    let map = build_morse_map(&code_path);

    let macro_lines: Vec<String> = std::fs::read_to_string(&macros_path)
        .unwrap()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    let mut codes: Vec<String> = macro_lines
        .iter()
        .map(|line| macro_to_morse(line, &map))
        .collect();
    // Always expose exactly three slots, one per button.
    codes.resize(3, String::new());

    let mut file = File::create(out.join("macros.rs")).unwrap();
    writeln!(file, "pub static MACRO_CODE: [&str; 3] = [").unwrap();
    for code in &codes {
        writeln!(file, "    {:?},", code).unwrap();
    }
    writeln!(file, "];").unwrap();

    println!("cargo:rerun-if-changed=code.txt");
    println!("cargo:rerun-if-changed=macros.txt");
}
