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

/// The start distance (`TMin`) of every `RayDesc x = { origin, start, direction, end }`, with the place of each.
/// A `RayDesc` parameter of a function is passed over: what it is given was made so.
fn ray_starts<'a>(name: &str, text: &'a str) -> Vec<(usize, &'a str)> {
    let mut starts = Vec::new();
    for (at, word) in text.match_indices("RayDesc") {
        let tail = &text[at + word.len()..];
        let named = tail.trim_start().trim_start_matches(|c: char| c == '_' || c.is_ascii_alphanumeric()).trim_start();
        if named.starts_with([')', ',']) {
            continue;
        }
        let made = named.strip_prefix('=').map(str::trim_start).filter(|made| made.starts_with('{'));
        let made = made.unwrap_or_else(|| panic!("{name}:{}: a RayDesc this test does not read", line(text, at)));
        let open = tail.len() - made.len();
        let (mut depth, mut values, mut from) = (0, Vec::new(), open + 1);
        for (i, c) in tail[open..].char_indices() {
            match c {
                '(' | '{' => depth += 1,
                ')' | '}' => depth -= 1,
                ',' if depth == 1 => {
                    values.push(tail[from..open + i].trim());
                    from = open + i + 1;
                }
                _ => {}
            }
            if depth == 0 {
                values.push(tail[from..open + i].trim());
                break;
            }
        }
        assert_eq!(values.len(), 4, "{name}:{}: a RayDesc of {values:?}", line(text, at));
        starts.push((at, values[1]));
    }
    starts
}

/// The last `float <var> = <value>;` before `at`: the value.
fn definition<'a>(text: &'a str, at: usize, var: &str) -> Option<&'a str> {
    let head = format!("float {var} = ");
    let from = text[..at].rfind(&head)? + head.len();
    Some(text[from..].split(';').next()?.trim())
}

/// Whether `value` is never negative by its form: `max(x, 0.0f)`, or `(x > 0.0f || isnan(x)) ? x : 0.0f`.
fn clamped_at_zero(value: &str) -> bool {
    let maximum = value.strip_prefix("max(").is_some_and(|rest| rest.ends_with(", 0.0f)"));
    let selected = value
        .strip_prefix('(')
        .and_then(|rest| rest.split(" > 0.0f").next())
        .is_some_and(|x| value == format!("({x} > 0.0f || isnan({x})) ? {x} : 0.0f"));
    maximum || selected
}

/// D3D12 leaves a ray whose `TMin` is below 0 undefined, and a start distance that comes from the title's data can
/// be: the translator clamps it (larp-shader `emit/rayquery.rs`, `emit_ray_valid`), and so must a replacement.
/// The clamps of the seven files that lacked one are adapted from VODKA v0.7.4 (skuza-oss/vodka,
/// GPL-3.0-or-later), shaders/replace.
#[test]
fn no_ray_query_starts_below_zero() {
    // Starts no clamp is needed for, read in the source: `a1b20bc4`'s two are a quarter of max(1e-4, x);
    // `17829ac7`'s two are traced under the test `0.0f <= start`.
    const READ: [(&str, &str); 4] = [
        ("replace/a1b20bc47e3c9597.compute.hlsl", "_1065"),
        ("replace/a1b20bc47e3c9597.compute.hlsl", "_8262"),
        ("replace/17829ac71aab4e8d.compute.hlsl", "_1082"),
        ("replace/17829ac71aab4e8d.compute.hlsl", "_1153"),
    ];
    let (mut rays, mut read) = (0, Vec::new());
    for (name, text) in sources() {
        for (at, start) in ray_starts(&name, &text) {
            rays += 1;
            if start == "0.0f" {
                continue;
            }
            let value = definition(&text, at, start).unwrap_or(start);
            if clamped_at_zero(value) {
                continue;
            }
            // By its own name, or by the one its definition gives it.
            let known = READ.iter().find(|(file, var)| *file == name && (*var == start || *var == value));
            match known {
                Some(entry) => read.push(*entry),
                None => panic!("{name}:{}: a ray starts at {start} = {value}, not clamped at 0", line(&text, at)),
            }
        }
    }
    assert!(rays >= 380, "only {rays} rays found: the search misses them");
    read.sort_unstable();
    let mut expected = READ;
    expected.sort_unstable();
    assert_eq!(read, expected, "the starts read by hand are no longer the ones in the sources");
}

/// `text` without the lines of its `#ifdef <name>` ... `#endif` blocks.
fn outside_ifdef(text: &str, name: &str) -> String {
    let mut depth = 0usize;
    let mut out = String::new();
    for line in text.lines() {
        let directive = line.trim_start();
        if depth > 0 {
            if directive.starts_with("#if") {
                depth += 1;
            } else if directive.starts_with("#endif") {
                depth -= 1;
            }
            continue;
        }
        if directive.strip_prefix("#ifdef").is_some_and(|rest| rest.trim() == name) {
            depth = 1;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// The counters at `u252` are read by a diagnostics build's report alone (`rt.rs`, `positions_report`), and an
/// atomic of every wave costs the card time: a replacement adds to them only where `COGNAC_RT_COUNTS` is defined,
/// in the build `apps/larp/build.rs` makes of it for such a program (`rt-counts/`). After VODKA v0.7.4
/// (skuza-oss/vodka, GPL-3.0-or-later), shaders/replace, whose `rt_count` has the same gate.
#[test]
fn only_the_counting_build_adds_to_the_counters() {
    let mut counting = Vec::new();
    for (name, text) in sources() {
        let Some(at) = text.find("register(u252") else {
            continue;
        };
        let declared = text[..at].trim_end().trim_end_matches(':').trim_end();
        let counters = declared.rsplit(char::is_whitespace).next().unwrap();
        let used = format!("{counters}.");
        assert!(text.contains(&used), "{name}: {counters} is declared and never used");
        assert!(
            !outside_ifdef(&text, "COGNAC_RT_COUNTS").contains(&used),
            "{name}: {counters} is used where COGNAC_RT_COUNTS is not defined"
        );
        counting.push(name);
    }
    assert!(counting.len() >= 6, "only {counting:?} declare the counters: the search misses them");
}

/// The source named `name` of `sources`.
fn source<'a>(sources: &'a [(String, String)], name: &str) -> &'a str {
    &sources.iter().find(|(file, _)| file == name).unwrap_or_else(|| panic!("{name} is gone")).1
}

/// The visibility texel's low half is the object plus 1: a texel with an instance and a low half of 0 has no
/// object, and object -1 would give the view at heap slot 0 as its index and vertex buffer. The four programs of
/// the projected decals take such a texel for no pixel. After larp #1418 (purple outlines) and VODKA v0.7.4
/// (skuza-oss/vodka, GPL-3.0-or-later), shaders/replace, which test two of the four.
#[test]
fn a_texel_without_an_object_is_no_pixel_of_a_decal() {
    let mut tested = Vec::new();
    for (name, text) in sources() {
        let Some(index) = text.find("(vis.y & 0xffffu) - 1u") else {
            continue;
        };
        let left = text[..index].contains("if ((vis.y & 0xffffu) == 0u) return false;");
        let passed = text.contains("has_obj = (vis.y & 0xffffu) != 0u;") && text.contains("if (has_obj && !(");
        assert!(left || passed, "{name}: goes on with object -1");
        tested.push(name);
    }
    let decals = ["1f1fbd86759b3da2", "b96880482a17f632", "c4183d3cbee28e8e", "e4a9f58e3acfcf7b"];
    assert_eq!(tested, decals.map(|hash| format!("replace/{hash}.compute.hlsl")));
}

/// A value that is no number ends as a wrong channel of the picture, purple outlines among them (larp #1418):
/// the roots, the normal and the view vector of the decals' two resolve programs and the first table's
/// coordinates in the final pass stay numbers. What the guards give needs a card; this keeps them in the sources.
#[test]
fn the_decals_and_the_final_pass_keep_their_numbers() {
    let sources = sources();
    for hash in ["c4183d3cbee28e8e", "e4a9f58e3acfcf7b"] {
        let name = format!("replace/{hash}.compute.hlsl");
        let text = source(&sources, &name);
        for x in ["u12", "u2", "u22", "u9b", "u21"] {
            assert!(text.contains(&format!("root({x})")), "{name}: no root of {x}");
            assert!(!text.contains(&format!("sqrt({x})")), "{name}: a bare sqrt of {x}");
        }
        assert!(text.contains("l69 = l69 > 0.0f ? rsqrt(l69) : 0.0f;"), "{name}: the decal's normal");
        assert!(text.contains("has_view = all(isfinite(view_vec));"), "{name}: the view vector");
        assert!(!text.contains("has_view = true;"), "{name}: the view vector");
    }
    let name = "replace/7c649c422f6208e4.pixel.hlsl";
    let text = source(&sources, name);
    for x in ["_201", "_202", "_203"] {
        assert!(text.contains(&format!("lut_log({x})")), "{name}: no guarded logarithm of {x}");
        assert!(!text.contains(&format!("log2({x})")), "{name}: a bare log2 of {x}");
    }
}

#[test]
fn an_ifdef_block_ends_at_its_own_endif() {
    let text = "a\n#ifdef X\nb\n#if Y\nc\n#endif\nd\n#endif\ne\n#ifdef XY\nf\n#endif\n";
    assert_eq!(outside_ifdef(text, "X"), "a\ne\n#ifdef XY\nf\n#endif\n");
}

#[test]
fn only_the_two_clamps_count_as_one() {
    assert!(clamped_at_zero("max(_1, 0.0f)"));
    assert!(clamped_at_zero("(_1 > 0.0f || isnan(_1)) ? _1 : 0.0f"));
    for other in ["_1", "max(_1, _2)", "(_1 == 0.0f) ? 0.0f : _2", "(_1 > 0.0f || isnan(_1)) ? _2 : 0.0f", "0.25f * _1"] {
        assert!(!clamped_at_zero(other), "{other}");
    }
    let text = "float t = max(_1, 0.0f);\nRayDesc r = { float3(_2, _3, _4), t, float3(0.0f, 1.0f, 0.0f), _5 };\nfloat t = _1;";
    let starts = ray_starts("text", text);
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].1, "t");
    assert_eq!(definition(text, starts[0].0, "t"), Some("max(_1, 0.0f)"));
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
