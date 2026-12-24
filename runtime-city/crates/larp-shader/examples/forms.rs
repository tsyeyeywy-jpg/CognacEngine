//! The title's saved programs through the translator, offline: what forms a program has and how
//! long their code is.
//!
//! `cargo run --release -p larp-shader --example forms -- <created-shaders.bin> <hashes.txt> [out]`
//!
//! `hashes.txt`: a program's 16 hex digits a line (what follows on the line is printed beside
//! it), or `all`: only the names of the programs of the store with loops a lane may walk alone. Per program: the loops over a wave's light bits a lane may walk alone and why the others
//! may not, the length of the two forms. With `out`, both forms are written there as
//! `wave/<hash>.dxil` and `lanes/<hash>.dxil`, as `COGNAC_SHADER_LAB`'s sets are, and the
//! console's container as `console/<hash>.dxbc`. With `--features host` and `FORMS_PIPELINES`,
//! the card's driver makes a pipeline of each form instead; with `FORMS_VALIDATE` Microsoft's
//! validator looks at each. `FORMS_PLACES`: where each refused loop is.

use std::collections::HashMap;
use std::path::PathBuf;

use larp_shader::emit::Form;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(store), Some(list)) = (args.next(), args.next()) else {
        return Err("forms <created-shaders.bin> <hashes.txt> [out]".into());
    };
    let out = args.next();
    larp_shader::emit::set_host_max_wave(32);
    larp_shader::emit::set_host_nvidia(true);
    larp_shader::emit::set_native_half(true);
    let every = list.as_os_str() == "all";
    let mut asked: Vec<(String, String)> = Vec::new();
    if !every {
        asked.extend(
            std::fs::read_to_string(list)?
                .lines()
                .filter_map(|l| Some((l.get(..16)?.to_owned(), l[16..].trim().to_owned()))),
        );
    }
    let bytes = std::fs::read(store)?;
    let mut at = 8;
    let mut found: HashMap<String, &[u8]> = HashMap::new();
    while let Some(len) = bytes.get(at..at + 4) {
        let len = u32::from_le_bytes(len.try_into()?) as usize;
        let Some(c) = bytes.get(at + 4..at + 4 + len) else { break };
        found.insert(blake3::hash(c).to_hex()[..16].to_owned(), c);
        at += 4 + len;
    }
    if every {
        asked.extend(found.keys().map(|h| (h.clone(), String::new())));
        asked.sort();
    }
    if let Some(out) = &out {
        for set in ["wave", "lanes", "console"] {
            std::fs::create_dir_all(out.join(set))?;
        }
    }
    println!("{} programs in the store, {} asked", found.len(), asked.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let lines = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..8 {
            // (translating a large program takes a deep stack)
            let work = || {
                loop {
                    let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((hash, note)) = asked.get(n) else { return };
                    let line = match found.get(hash) {
                        // (compute programs, the ones the runtime chooses forms of)
                        Some(code) if every && std::env::var_os("FORMS_SKIPS").is_some() => match skips(code) {
                            Some(line) => line,
                            None => continue,
                        },
                        Some(code) if every => match larp_shader::emit::light_loops(code) {
                            Ok((0, _)) | Err(_) => continue,
                            Ok((own, _)) => format!("own {own}"),
                        },
                        #[cfg(feature = "host")]
                        Some(code) if std::env::var_os("FORMS_PIPELINES").is_some() => pipelines(code),
                        #[cfg(feature = "host")]
                        Some(code) if std::env::var_os("FORMS_VALIDATE").is_some() => validated(code),
                        code => one(hash, code.copied(), out.as_ref()),
                    };
                    lines.lock().unwrap().push((n, format!("{hash}\t{note}\t{line}")));
                }
            };
            let _ = std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, work);
        }
    });
    let mut lines = lines.into_inner()?;
    lines.sort();
    lines.iter().for_each(|l| println!("{}", l.1));
    Ok(())
}

/// Microsoft's validator on every form of the program (`FORMS_VALIDATE`).
#[cfg(feature = "host")]
fn validated(code: &[u8]) -> String {
    use larp_shader::emit::validator::Validator;
    let mut validator = match Validator::load(Validator::default_path().as_deref()) {
        Ok(v) => v,
        Err(e) => return format!("no validator: {e}"),
    };
    let half = larp_shader::emit::half_waves_known(code);
    let mut wrong = Vec::new();
    for bits in 0..8 {
        let form = Form { own_lanes: bits & 1 != 0, skips: bits & 2 != 0, half_waves: bits & 4 != 0 };
        if form.half_waves && !half {
            continue;
        }
        match larp_shader::emit::translate_form(code, form) {
            Ok(mut made) => {
                if let Err(e) = validator.validate(&mut made.dxil) {
                    wrong.push(format!("{form:?}: {}", e.replace('\n', " ")));
                }
            }
            Err(e) => wrong.push(format!("{form:?}: NOT TRANSLATED {e}")),
        }
    }
    if wrong.is_empty() { "valid".into() } else { format!("REFUSED {}", wrong.join("; ")) }
}

/// Whether the form that goes around work no lane keeps is another program.
fn skips(code: &[u8]) -> Option<String> {
    let made = |skips| larp_shader::emit::translate_form(code, Form { skips, ..Form::default() }).ok();
    let a = made(false).filter(|a| a.stage == larp_shader::native::HwStage::Cs)?;
    let b = made(true)?;
    (a.dxil != b.dxil).then(|| format!("{} -> {}", a.dxil.len(), b.dxil.len()))
}

fn one(hash: &str, code: Option<&[u8]>, out: Option<&PathBuf>) -> String {
    let Some(code) = code else { return "not in the store".into() };
    if let Some(out) = out {
        let _ = std::fs::write(out.join("console").join(format!("{hash}.dxbc")), code);
    }
    let (own, not) = match larp_shader::emit::light_loops(code) {
        Ok(found) => found,
        Err(e) => return format!("no analysis: {e}"),
    };
    let mut why: HashMap<&str, usize> = HashMap::new();
    not.iter().for_each(|n| *why.entry(n.1).or_default() += 1);
    let mut why: Vec<_> = why.into_iter().map(|(w, n)| format!("{n} x {w}")).collect();
    why.sort();
    if std::env::var_os("FORMS_PLACES").is_some() {
        why.extend(not.iter().map(|(at, w)| format!("\n    {at:#x} {w}")));
    }
    // `FORMS_SKIPS`: the form that goes around work no lane keeps, not the lanes' own loops.
    let skips = std::env::var_os("FORMS_SKIPS").is_some();
    let form = |on: bool| {
        let form = Form { own_lanes: on && !skips, skips: on && skips, ..Form::default() };
        larp_shader::emit::translate_form(code, form)
    };
    let lengths = match (form(false), form(true)) {
        (Ok(a), Ok(b)) => {
            if let Some(out) = out.filter(|_| a.dxil != b.dxil) {
                for (set, f) in [("wave", &a), ("lanes", &b)] {
                    let _ = std::fs::write(out.join(set).join(format!("{hash}.dxil")), &f.dxil);
                }
            }
            format!("{} -> {}{}", a.dxil.len(), b.dxil.len(), if a.dxil == b.dxil { " same" } else { "" })
        }
        (a, b) => format!("{:?} / {:?}", a.err(), b.err()),
    };
    format!("own {own}\t{lengths}\t{}", why.join("; "))
}

/// The card's driver takes each form: the milliseconds it compiles them in, or why it does not.
#[cfg(feature = "host")]
fn pipelines(code: &[u8]) -> String {
    let host = match larp_shader::emit::host::Host::new() {
        Ok(host) => host,
        Err(e) => return e,
    };
    let half = larp_shader::emit::half_waves_known(code);
    let form = |own_lanes, half_waves, skips| Form { own_lanes, half_waves, skips };
    let forms = [
        ("as is", form(false, false, false)),
        ("own lanes", form(true, false, false)),
        ("own lanes, half waves", form(true, true, false)),
        ("skips", form(false, false, true)),
        ("own lanes, skips", form(true, half, true)),
    ];
    let mut out = Vec::new();
    for (name, form) in forms.into_iter().filter(|f| !f.1.half_waves || half) {
        out.push(match larp_shader::emit::translate_form(code, form) {
            Ok(shader) => {
                let at = std::time::Instant::now();
                match host.compute_pipeline(&shader) {
                    Ok(_) => format!("{name}: {} bytes, {} ms", shader.dxil.len(), at.elapsed().as_millis()),
                    Err(e) => format!("{name}: REFUSED {e}"),
                }
            }
            Err(e) => format!("{name}: NOT TRANSLATED {e}"),
        });
    }
    out.join("\t")
}
