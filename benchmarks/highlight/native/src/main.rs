use serde_json::{json, Value};
use std::io;
use std::time::Instant;
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

fn config(lang: &str) -> HighlightConfiguration {
    use tree_sitter_javascript as js;
    use tree_sitter_typescript as ts;
    let (grammar, queries) = match lang {
        "typescript" | "tsx" => (
            if lang == "tsx" {
                ts::LANGUAGE_TSX
            } else {
                ts::LANGUAGE_TYPESCRIPT
            },
            vec![
                ts::HIGHLIGHTS_QUERY,
                js::HIGHLIGHT_QUERY,
                if lang == "tsx" {
                    js::JSX_HIGHLIGHT_QUERY
                } else {
                    ""
                },
            ],
        ),
        "rust" => (
            tree_sitter_rust::LANGUAGE,
            vec![tree_sitter_rust::HIGHLIGHTS_QUERY],
        ),
        "json" => (
            tree_sitter_json::LANGUAGE,
            vec![tree_sitter_json::HIGHLIGHTS_QUERY],
        ),
        _ => panic!("unsupported language"),
    };
    let mut config =
        HighlightConfiguration::new(grammar.into(), lang, &queries.join("\n"), "", "").unwrap();
    // Keep distinct capture names instead of assuming a particular theme.
    let names = config
        .query
        .capture_names()
        .iter()
        .map(|name| name.to_string())
        .collect::<Vec<_>>();
    config.configure(&names);
    config
}

fn elapsed(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

fn measure(h: &mut Highlighter, c: &HighlightConfiguration, text: &str, probe: usize) -> Value {
    let start = Instant::now();
    let events = h
        .highlight(c, text.as_bytes(), None, |_| None)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let parse = elapsed(start);
    let convert = Instant::now();
    let (mut bytes, mut offset) = (0, 0u32);
    let mut stack = vec![0u32];
    let mut ranges = Vec::new();
    for event in events {
        match event {
            HighlightEvent::HighlightStart(id) => stack.push(id.0 as u32 + 1),
            HighlightEvent::HighlightEnd => {
                stack.pop().unwrap();
            }
            HighlightEvent::Source { start, end } => {
                assert_eq!(start, bytes);
                let next = offset + text[start..end].encode_utf16().count() as u32;
                if next > offset {
                    ranges.extend([offset, next, *stack.last().unwrap()]);
                }
                offset = next;
                bytes = end;
            }
        }
    }
    let pack = elapsed(convert);
    assert_eq!(bytes, text.len());
    assert_eq!(offset as usize, text.encode_utf16().count());
    let style = ranges
        .chunks_exact(3)
        .find(|r| r[0] as usize <= probe && probe < r[1] as usize)
        .and_then(|r| r[2].checked_sub(1))
        .map(|id| c.query.capture_names()[id as usize]);
    json!({"parse":parse,"pack":pack,"total":parse+pack,"bytes":ranges.len()*4,"probe":style})
}

fn main() {
    let input: Value = serde_json::from_reader(io::stdin()).unwrap();
    let text = input["text"].as_str().unwrap();
    let edited = input["edited"].as_str().unwrap();
    let probe = input["probe"].as_u64().unwrap() as usize;
    let start = Instant::now();
    let config = config(input["lang"].as_str().unwrap());
    let mut h = Highlighter::new();
    let init = elapsed(start);
    let first = measure(&mut h, &config, text, probe);
    let mut warm = vec![];
    let mut edits = vec![];
    for _ in 0..input["runs"].as_u64().unwrap() {
        warm.push(measure(&mut h, &config, text, probe));
    }
    for i in 0..warm.len() {
        edits.push(measure(
            &mut h,
            &config,
            if i % 2 == 0 { edited } else { text },
            probe,
        ));
    }
    let mut usage = unsafe { std::mem::zeroed::<libc::rusage>() };
    assert_eq!(unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) }, 0);
    let rss = usage.ru_maxrss as f64
        / if cfg!(target_os = "macos") {
            1048576.
        } else {
            1024.
        };
    println!(
        "{}",
        json!({"init":init,"first":first,"warm":warm,"edits":edits,"rss":rss})
    );
}
