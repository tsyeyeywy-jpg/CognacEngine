//! Rules the hand-written sources in `shaders/replace` keep, checked on the sources themselves (no card, no
//! dxc): a file added or edited without one of them fails here.

use std::path::Path;

/// Every source (`.hlsl`, `.hlsli`) of the replacement folders: its name, and its text with the comments
/// blanked.
fn sources() -> Vec<(String, String)> {
    let shaders = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders");
    let mut sources = Vec::new();
    for folder in ["replace"] {
        let dir = shaders.join(folder);
        for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.ends_with(".hlsl") || name.ends_with(".hlsli") {
                sources.push((format!("{folder}/{name}"), without_comments(&std::fs::read_to_string(&path).unwrap())));
            }
        }
    }
    sources.sort();
    assert!(sources.len() >= 89, "the replacement sources are gone: {} found", sources.len());
    sources
}

/// `text` with every comment blanked; a line keeps its number.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('/') {
        let (code, tail) = rest.split_at(at);
        out.push_str(code);
        let comment = match tail.as_bytes().get(1) {
            Some(b'/') => tail.find('\n').unwrap_or(tail.len()),
            Some(b'*') => tail[2..].find("*/").map_or(tail.len(), |end| end + 4),
            _ => {
                out.push('/');
                rest = &tail[1..];
                continue;
            }
        };
        out.extend(tail[..comment].chars().map(|c| if c == '\n' { '\n' } else { ' ' }));
        rest = &tail[comment..];
    }
    out.push_str(rest);
    out
}

/// The line `at` is on, from 1.
fn line(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}

/// The template arguments of every `RayQuery<...>`, with the place of each.
fn ray_queries(text: &str) -> Vec<(usize, &str)> {
    text.match_indices("RayQuery")
        .filter_map(|(at, word)| {
            let tail = text[at + word.len()..].trim_start();
            let args = tail.strip_prefix('<')?;
            Some((at, args[..args.find('>')?].trim()))
        })
        .collect()
}

/// The structures the layer builds hold triangles only (`rt.rs`, `describe`, refuses every other geometry type,
/// and with it the whole structure), and the translator's queries say so to the driver with
/// `RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES` (larp-shader `emit/rayquery.rs`): the replacements' do too. VODKA v0.7.4
/// (skuza-oss/vodka, GPL-3.0-or-later) set it in all of its hand-written files.
#[test]
fn every_ray_query_skips_procedural_primitives() {
    let mut queries = 0;
    for (name, text) in sources() {
        for (at, args) in ray_queries(&text) {
            queries += 1;
            assert!(
                args.split('|').any(|flag| flag.trim() == "RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES"),
                "{name}:{}: RayQuery<{args}> without RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES",
                line(&text, at)
            );
        }
    }
    assert!(queries >= 380, "only {queries} ray queries found: the search misses them");
}

#[test]
fn comments_are_blanked_and_lines_kept() {
    let text = "a / b; // RayQuery<X>\n/* RayQuery<Y>\n */ RayQuery < A | B > q;";
    let code = without_comments(text);
    assert_eq!(code.len(), text.len());
    assert_eq!(code.matches('\n').count(), 2);
    let queries = ray_queries(&code);
    assert_eq!(queries.len(), 1);
    assert_eq!((line(&code, queries[0].0), queries[0].1), (3, "A | B"));
}
