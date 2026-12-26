//! A feature crate's domain is pure: nothing under `src/domain` names what
//! does IO, keeps time, draws randomness or starts a thread, and nothing of
//! `infrastructure`. A feature's layers are modules of one crate, so its
//! `Cargo.toml` cannot say that; a test of the crate reads its domain's
//! source through [`read`] and does. A utility crate that claims the same of
//! itself (keepdeck-vt) is read whole through [`read_utility`]: every module
//! under its `src` is its own to name, and the rest below holds as for a
//! domain.
//!
//! Every path in the domain's code is read by its root — a `use` line and a
//! path written inline alike, `::std` too:
//! - `crate::` goes on into `domain`;
//! - `super::super` is refused, `self::super::super` too: from a domain file
//!   it climbs out of the domain, and none needs it; nor does
//!   `domain/mod.rs` use `super`;
//! - `std`, `core` and `alloc` only for borrowing, comparing, collections,
//!   formatting, iterators, `mem`, operators and ranges, slices and string
//!   slices, and of their other parts a span
//!   of time (`time::Duration`), shared ownership of a value (`sync::Arc`),
//!   a value computed once (`sync::LazyLock`, `sync::OnceLock`), a count
//!   that is never zero (`num::NonZeroUsize`) and a vector taken apart one
//!   value at a time (`vec::IntoIter`) — each item named on its own path,
//!   so no lock or atomic comes in beside it, nor any of `num`'s other
//!   types or `vec`'s other iterators;
//! - of the crate's own dependencies — any table of them, one target's
//!   included — only the ones its test allows; one the crate adds later is
//!   refused with no edit to the test.
//!
//! Refused wherever they stand: the hashed collections, whose order is drawn
//! at random for each run, so a machine that walks one would list its
//! effects in an order that changes from run to run; and the macros that
//! print or keep state per thread.
//!
//! Test code is not read — a `tests.rs` file and a module under
//! `#[cfg(test)]`. What a test writes — the wire examples for TS, ts-rs's
//! bindings — is the test's IO, not the domain's. `#[cfg(test)]` on anything
//! but a module is read as code: what it stands on cannot be told apart from
//! what follows it.
//!
//! A module of an infrastructure that claims to know no platform (a render
//! loop that names no AppKit type) is read alone through [`read_file`],
//! against the paths its test refuses.
//!
//! Beyond a reading of the source, and left to review: what a macro expands
//! to, what an allowed dependency does inside, and a crate renamed on the way
//! in (`use std as s`).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// What the domain may take from the standard library.
const STD: &[&str] = &["borrow", "cmp", "collections", "fmt", "iter", "mem", "ops", "slice", "str"];

/// The items the domain may take from parts of the standard library it may
/// not take whole: none of them keeps time, does IO or holds state that
/// changes under a reader. `NonZeroUsize` is a plain value, a `usize` the
/// type holds to never being zero; `vec::IntoIter` owns the values it hands
/// out in order, changed only through its own `&mut`, as the vector it
/// came from was.
const STD_ITEMS: &[(&str, &str)] = &[
    ("time", "Duration"),
    ("sync", "Arc"),
    ("sync", "LazyLock"),
    ("sync", "OnceLock"),
    ("num", "NonZeroUsize"),
    ("vec", "IntoIter"),
];

/// The macros that print, or keep state per thread.
const MACROS: &[&str] = &["print", "println", "eprint", "eprintln", "dbg", "thread_local"];

/// The collections whose order is drawn at random for each run.
const HASHED: &[&str] = &["HashMap", "HashSet", "RandomState"];

/// The words of Rust that can stand right before a path's leading `::`; a
/// path segment never is one of them.
const KEYWORDS: &[&str] = &[
    "as", "async", "box", "break", "const", "dyn", "else", "enum", "extern", "fn", "for", "if", "impl", "in", "let", "loop", "match",
    "mod", "move", "mut", "pub", "ref", "return", "static", "struct", "trait", "type", "unsafe", "use", "where", "while", "yield",
];

/// What a reading of a crate's source found.
#[derive(Debug)]
pub struct Reading {
    /// The files that were read, test files left out.
    pub files: Vec<PathBuf>,
    /// The names the crate's own dependencies give, as Rust spells them.
    pub dependencies: BTreeSet<String>,
    /// Why each path or macro that breaks the domain's purity does, by file
    /// and line.
    pub breaches: Vec<String>,
}

/// Read the domain of the crate at `crate_dir` — its `src/domain` — with
/// `allowed` the crate's dependencies the domain may name.
pub fn read(crate_dir: &Path, allowed: &[&str]) -> Reading {
    read_source(crate_dir, Scope::Domain, allowed)
}

/// Read the whole source of the utility crate at `crate_dir` — its `src` —
/// with `allowed` the dependencies it may name.
pub fn read_utility(crate_dir: &Path, allowed: &[&str]) -> Reading {
    read_source(crate_dir, Scope::Crate, allowed)
}

/// Read one file of the crate at `crate_dir` — `file`, its path from there —
/// for the paths it must not name: each of `refused` is the start of a path
/// by its segments, up to three (`objc2_quartz_core`, `std::thread`,
/// `crate::infrastructure::macos`). A path that opens a group before the
/// refused segments end is not caught.
pub fn read_file(crate_dir: &Path, file: &str, refused: &[&str]) -> Reading {
    let manifest = fs::read_to_string(crate_dir.join("Cargo.toml")).expect("Cargo.toml");
    let path = crate_dir.join(file);
    let source = fs::read_to_string(&path).expect("read the source file");
    let breaches = refused_in(Path::new(file), &source, refused);
    Reading { files: vec![path], dependencies: dependencies(&manifest), breaches }
}

/// What is read, and how far its code may reach within its crate.
#[derive(Clone, Copy, PartialEq)]
enum Scope {
    /// `src/domain`: nothing of the crate beyond it.
    Domain,
    /// `src`: the whole crate.
    Crate,
}

fn read_source(crate_dir: &Path, scope: Scope, allowed: &[&str]) -> Reading {
    let manifest = fs::read_to_string(crate_dir.join("Cargo.toml")).expect("Cargo.toml");
    let dependencies = dependencies(&manifest);
    let root = match scope {
        Scope::Domain => "src/domain",
        Scope::Crate => "src",
    };
    let mut files = Vec::new();
    rust_files(&crate_dir.join(root), &mut files);
    let mut breaches = Vec::new();
    for file in &files {
        let source = fs::read_to_string(file).expect("read a source file");
        breaches.extend(breaches_in(file.strip_prefix(crate_dir).unwrap_or(file), scope, &source, &dependencies, allowed));
    }
    Reading { files, dependencies, breaches }
}

/// The names a manifest's dependencies give, as Rust spells them: every
/// table of them — `[dependencies]`, one target's, and a dependency written
/// as a table of its own.
fn dependencies(manifest: &str) -> BTreeSet<String> {
    let mut inside = false;
    let mut names = BTreeSet::new();
    for line in manifest.lines().map(str::trim) {
        if let Some(header) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            inside = header == "dependencies" || header.ends_with(".dependencies");
            if let Some(name) = header.strip_prefix("dependencies.") {
                names.insert(name.trim().replace('-', "_"));
            }
        } else if inside && !line.starts_with('#') {
            if let Some((name, _)) = line.split_once('=') {
                names.insert(name.trim().replace('-', "_"));
            }
        }
    }
    names
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir).expect("read the source").map(|entry| entry.expect("entry").path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") && path.file_name().is_some_and(|name| name != "tests.rs") {
            out.push(path);
        }
    }
}

/// Why each path or macro in one file read in `scope`, `file` its path from
/// the crate's root, breaks its purity.
fn breaches_in(file: &Path, scope: Scope, source: &str, dependencies: &BTreeSet<String>, allowed: &[&str]) -> Vec<String> {
    let code = without_tests(&code_of(source));
    let in_domain = scope == Scope::Domain;
    let is_domain_root = file.ends_with("src/domain/mod.rs");
    let tokens = tokens(&code);
    let mut found = Vec::new();
    for (i, (line, token)) in tokens.iter().enumerate() {
        let Token::Ident(root) = token else { continue };
        let at = format!("{}:{line}", file.display());
        if matches!(tokens.get(i + 1), Some((_, Token::Bang))) && MACROS.contains(&root.as_str()) {
            found.push(format!("{at}: `{root}!` prints or keeps state per thread"));
            continue;
        }
        if HASHED.contains(&root.as_str()) {
            found.push(format!("{at}: `{root}` walks in an order drawn at random"));
            continue;
        }
        let Some((next, then)) = path_at(&tokens, i) else { continue };
        let path = format!("{root}::{}", next.unwrap_or("…"));
        match root.as_str() {
            "crate" if in_domain && next != Some("domain") => found.push(format!("{at}: `{path}` leaves the domain")),
            "super" if in_domain && next == Some("super") => found.push(format!("{at}: `super::super` climbs out of the domain")),
            "super" if in_domain && is_domain_root => found.push(format!("{at}: `super` from the domain's root is the crate's root")),
            // `self::super…` is the same climb, spelled from here.
            "self" if in_domain && next == Some("super") && (then == Some("super") || is_domain_root) => {
                found.push(format!("{at}: `self::super` climbs out of the domain"))
            }
            "std" | "core" | "alloc" => {
                let pure = next.is_some_and(|module| STD.contains(&module))
                    || STD_ITEMS.iter().any(|&(module, item)| next == Some(module) && then == Some(item));
                if !pure {
                    found.push(format!("{at}: `{path}` is not one of the standard library's pure parts"));
                }
            }
            name if dependencies.contains(name) && !allowed.contains(&name) => {
                found.push(format!("{at}: `{path}` is a dependency the domain may not name"));
            }
            _ => {}
        }
    }
    found
}

/// Why each path in one file, `file` its path from the crate's root, that
/// starts with one of `refused` must not be there.
fn refused_in(file: &Path, source: &str, refused: &[&str]) -> Vec<String> {
    let tokens = tokens(&without_tests(&code_of(source)));
    let mut found = Vec::new();
    for (i, (line, token)) in tokens.iter().enumerate() {
        let Token::Ident(root) = token else { continue };
        let Some((next, then)) = path_at(&tokens, i) else { continue };
        let segments: Vec<&str> = [Some(root.as_str()), next, then].into_iter().map_while(|segment| segment).collect();
        let starts = |path: &str| {
            let wanted: Vec<&str> = path.split("::").collect();
            segments.len() >= wanted.len() && segments.iter().zip(&wanted).all(|(segment, wanted)| segment == wanted)
        };
        if let Some(path) = refused.iter().find(|path| starts(path)) {
            found.push(format!("{}:{line}: `{}` is refused here (`{path}`)", file.display(), segments.join("::")));
        }
    }
    found
}

/// The two segments after `tokens[i]`, if a path starts there; each None
/// where the path ends or opens a group.
fn path_at(tokens: &[(usize, Token)], i: usize) -> Option<(Option<&str>, Option<&str>)> {
    let ident = |i: usize| match tokens.get(i) {
        Some((_, Token::Ident(name))) => Some(name.as_str()),
        _ => None,
    };
    let is_path = |i: usize| matches!(tokens.get(i), Some((_, Token::Path)));
    // A segment after `::` is no root — unless that `::` leads the path:
    // nothing named before it, or only a keyword (`use ::std`,
    // `return ::std::…`).
    let named_before = match tokens.get(i.wrapping_sub(2)) {
        Some((_, Token::Ident(before))) => !KEYWORDS.contains(&before.as_str()),
        // The end of a generic, `Vec::<u8>::new` — but not a return
        // type's arrow, `-> ::std::…`.
        Some((_, Token::Other('>'))) => !matches!(tokens.get(i.wrapping_sub(3)), Some((_, Token::Other('-')))),
        _ => false,
    };
    let leads = i < 2 || !named_before;
    if !is_path(i + 1) || (i > 0 && is_path(i - 1) && !leads) {
        return None;
    }
    let then = if is_path(i + 3) { ident(i + 4) } else { None };
    Some((ident(i + 2), then))
}

/// The source with comments gone and every string and char literal emptied,
/// newlines kept so a line number still points at the source.
fn code_of(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '/' && at(i + 1) == Some('/') {
            while at(i).is_some_and(|c| c != '\n') {
                i += 1;
            }
        } else if c == '/' && at(i + 1) == Some('*') {
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && at(i + 1) == Some('/')) {
                if chars[i] == '\n' {
                    out.push('\n');
                }
                i += 1;
            }
            i += 2;
        } else if c == 'r' && matches!(at(i + 1), Some('"' | '#')) && !i.checked_sub(1).and_then(at).is_some_and(|p| p.is_alphanumeric() || p == '_') {
            let mut j = i + 1;
            let mut hashes = 0;
            while at(j) == Some('#') {
                hashes += 1;
                j += 1;
            }
            if at(j) != Some('"') {
                out.push(c);
                i += 1;
                continue;
            }
            j += 1;
            while j < chars.len() && !(chars[j] == '"' && (1..=hashes).all(|k| at(j + k) == Some('#'))) {
                if chars[j] == '\n' {
                    out.push('\n');
                }
                j += 1;
            }
            out.push_str("\"\"");
            i = j + 1 + hashes;
        } else if c == '"' {
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' {
                    i += 1;
                }
                if at(i) == Some('\n') {
                    out.push('\n');
                }
                i += 1;
            }
            out.push_str("\"\"");
            i += 1;
        } else if c == '\'' && at(i + 1) == Some('\\') {
            i += 3;
            while at(i).is_some_and(|c| c != '\'') {
                i += 1;
            }
            out.push_str("' '");
            i += 1;
        } else if c == '\'' && at(i + 2) == Some('\'') {
            out.push_str("' '");
            i += 3;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// The code with every module under `#[cfg(test)]` blanked, lines kept. The
/// attribute on anything else is left, and what follows it read.
fn without_tests(code: &str) -> String {
    const TEST: &str = "#[cfg(test)]";
    let mut code = code.to_string();
    let mut from = 0;
    while let Some(found) = code[from..].find(TEST) {
        let start = from + found;
        let after = start + TEST.len();
        from = after;
        let rest = &code[after..];
        let item = rest.trim_start();
        let item = item.strip_prefix("pub ").unwrap_or(item).trim_start();
        if !item.starts_with("mod ") {
            continue;
        }
        let end = match (rest.find(';'), rest.find('{')) {
            (Some(semi), Some(brace)) if semi < brace => after + semi + 1,
            (Some(semi), None) => after + semi + 1,
            (_, Some(brace)) => {
                let mut depth = 0usize;
                let mut end = code.len();
                for (offset, c) in code[after + brace..].char_indices() {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = after + brace + offset + 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                end
            }
            (None, None) => code.len(),
        };
        let blank: String = code[start..end].chars().map(|c| if c == '\n' { '\n' } else { ' ' }).collect();
        code.replace_range(start..end, &blank);
        from = end;
    }
    code
}

#[derive(Debug, PartialEq)]
enum Token {
    Ident(String),
    Path,
    Bang,
    Other(char),
}

fn tokens(code: &str) -> Vec<(usize, Token)> {
    let chars: Vec<char> = code.chars().collect();
    let mut out = Vec::new();
    let mut line = 1;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push((line, Token::Ident(chars[start..i].iter().collect())));
        } else if c == ':' && chars.get(i + 1) == Some(&':') {
            out.push((line, Token::Path));
            i += 2;
        } else if c == '!' {
            out.push((line, Token::Bang));
            i += 1;
        } else {
            out.push((line, Token::Other(c)));
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "[dependencies]\nserde = \"1\"\ndiesel = \"2\"\n\n[target.'cfg(unix)'.dependencies]\nlibc = \"0.2\"\n\n[dependencies.ts-rs]\nversion = \"12\"\n\n[dev-dependencies]\ntempfile = \"3\"\n";

    /// What one file of a domain whose crate depends on serde, diesel, libc
    /// and ts-rs, and lets its domain name serde and ts-rs, breaks.
    fn breaches(file: &str, source: &str) -> Vec<String> {
        breaches_in(Path::new(file), Scope::Domain, source, &dependencies(MANIFEST), &["serde", "ts_rs"])
    }

    /// What one file of a utility crate with the same dependencies, read
    /// whole, breaks.
    fn utility_breaches(source: &str) -> Vec<String> {
        breaches_in(Path::new("src/grid.rs"), Scope::Crate, source, &dependencies(MANIFEST), &["serde", "ts_rs"])
    }

    fn breaches_of(source: &str) -> Vec<String> {
        breaches("src/domain/rules.rs", source)
    }

    #[test]
    fn every_table_of_dependencies_is_read_and_dev_dependencies_are_not() {
        let names: Vec<String> = dependencies(MANIFEST).into_iter().collect();
        assert_eq!(names, ["diesel", "libc", "serde", "ts_rs"]);
    }

    #[test]
    fn the_pure_parts_of_the_standard_library_and_the_allowed_dependencies_pass() {
        let source = "use std::collections::BTreeMap;\nuse std::borrow::Cow;\nuse std::cmp::Ordering;\nuse core::fmt;\nuse std::time::Duration;\nuse std::ops::Range;\nfn f(b: &[u8]) { let _ = std::str::from_utf8(b); }\nuse serde::Serialize;\nuse ts_rs::TS;\nuse crate::domain::model::Task;\nuse super::model;\n";
        assert_eq!(breaches_of(source), Vec::<String>::new());
    }

    #[test]
    fn a_utility_names_its_own_modules_and_is_held_to_the_rest() {
        assert_eq!(utility_breaches("use crate::grid::Row;\nuse super::super::parser;\nuse self::super::super::lines;\n"), Vec::<String>::new());
        assert_eq!(utility_breaches("fn go() { std::thread::spawn(|| {}); }").len(), 1);
        assert_eq!(utility_breaches("use std::time::Instant;").len(), 1);
        assert_eq!(utility_breaches("use diesel::prelude::*;").len(), 1);
        assert_eq!(utility_breaches("use std::collections::HashMap;").len(), 1);
    }

    #[test]
    fn io_time_and_threads_of_the_standard_library_are_refused_wherever_they_stand() {
        assert_eq!(breaches_of("use std::fs;").len(), 1);
        assert_eq!(breaches_of("fn now() { let _ = std::time::SystemTime::now(); }").len(), 1);
        assert_eq!(breaches_of("fn go() { ::std::thread::spawn(|| {}); }").len(), 1);
        assert_eq!(breaches_of("fn f() -> ::std::io::Result<()> { Ok(()) }").len(), 1);
    }

    #[test]
    fn of_a_part_taken_by_item_only_its_named_items_pass() {
        assert!(breaches_of("use std::sync::Arc;\nuse std::sync::LazyLock;\nuse std::sync::OnceLock;\nuse std::time::Duration;").is_empty());
        assert_eq!(breaches_of("use std::sync::Mutex;").len(), 1);
        assert_eq!(breaches_of("use std::sync::atomic::AtomicU64;").len(), 1);
        assert_eq!(breaches_of("use std::time::Instant;").len(), 1);
        // A group could bring a lock in beside an allowed item.
        assert_eq!(breaches_of("use std::sync::{Arc, Mutex};").len(), 1);
    }

    #[test]
    fn a_count_never_zero_and_a_vector_taken_apart_pass_by_item_alone() {
        let source = "use std::num::NonZeroUsize;\nfn g(n: core::num::NonZeroUsize) -> usize { n.get() }\nstruct S { parts: std::vec::IntoIter<u8> }\nfn f(n: usize) -> Option<NonZeroUsize> { std::num::NonZeroUsize::new(n) }\n";
        assert_eq!(breaches_of(source), Vec::<String>::new());
        assert_eq!(utility_breaches(source), Vec::<String>::new());
        // Their neighbours stay refused, and so do their parts whole.
        for source in [
            "use std::num::NonZeroU64;",
            "use std::num::Wrapping;",
            "use std::num;",
            "use std::num::*;",
            "use std::num::{NonZeroUsize, NonZeroU8};",
            "use std::vec::Drain;",
            "use std::vec;",
            "use std::vec::*;",
            "use std::vec::{IntoIter, Drain};",
            "use std::cell::Cell;",
            "use std::collections::HashMap;",
            "use std::collections::HashSet;",
        ] {
            assert_eq!(utility_breaches(source).len(), 1, "{source}");
        }
    }

    #[test]
    fn a_dependency_the_domain_may_not_name_is_refused_and_one_it_may_is_not() {
        assert_eq!(breaches_of("use diesel::prelude::*;"), ["src/domain/rules.rs:1: `diesel::prelude` is a dependency the domain may not name"]);
        assert_eq!(breaches_of("fn f() { libc::getpid(); }").len(), 1);
        assert!(breaches_of("use serde::Deserialize;").is_empty());
    }

    #[test]
    fn leaving_the_domain_is_refused() {
        assert_eq!(breaches_of("use crate::infrastructure::store;").len(), 1);
        assert_eq!(breaches_of("use super::super::infrastructure;").len(), 1);
        assert_eq!(breaches_of("use self::super::super::x;").len(), 1);
        assert_eq!(breaches("src/domain/mod.rs", "use super::infrastructure;").len(), 1);
        assert_eq!(breaches("src/domain/mod.rs", "use self::super::infrastructure;").len(), 1);
    }

    #[test]
    fn hashed_collections_and_printing_macros_are_refused() {
        assert_eq!(breaches_of("use std::collections::HashMap;").len(), 1);
        assert_eq!(breaches_of("fn f() { println!(\"x\"); }").len(), 1);
        assert_eq!(breaches_of("thread_local! { static X: u8 = 0; }").len(), 1);
    }

    #[test]
    fn comments_strings_and_test_modules_are_not_read() {
        let source = "// use std::fs;\n/* std::thread */\nconst A: &str = \"std::fs\";\nconst B: &str = r#\"std::net\"#;\n#[cfg(test)]\nmod tests { use std::fs; }\n";
        assert_eq!(breaches_of(source), Vec::<String>::new());
    }

    #[test]
    fn a_test_attribute_on_anything_but_a_module_is_read_as_code() {
        assert_eq!(breaches_of("#[cfg(test)]\nfn helper() { std::fs::read(\"x\").ok(); }").len(), 1);
    }

    /// What a file read against the paths a platform-free module refuses
    /// breaks.
    fn refused_of(source: &str) -> Vec<String> {
        refused_in(Path::new("src/infrastructure/render_loop.rs"), source, &["objc2_quartz_core", "std::thread", "crate::infrastructure::macos"])
    }

    #[test]
    fn a_file_read_alone_names_none_of_the_paths_it_refuses() {
        assert_eq!(
            refused_of("use objc2_quartz_core::CALayer;"),
            ["src/infrastructure/render_loop.rs:1: `objc2_quartz_core::CALayer` is refused here (`objc2_quartz_core`)"]
        );
        assert_eq!(refused_of("fn go() { ::std::thread::spawn(|| {}); }").len(), 1);
        assert_eq!(refused_of("use crate::infrastructure::macos::fonts;").len(), 1);
        assert!(refused_of("use std::sync::Mutex;\nuse crate::infrastructure::paint::Painter;\nuse wgpu::Device;\nuse objc2_quartz_core_extra::X;").is_empty());
        assert!(refused_of("#[cfg(test)]\nmod tests { use objc2_quartz_core::CALayer; }").is_empty());
    }

    #[test]
    fn a_segment_after_a_path_is_no_root() {
        assert!(breaches_of("fn f() { let _ = model::std::fs; }").is_empty());
        assert!(breaches_of("fn f() { Vec::<u8>::new(); }").is_empty());
    }
}
