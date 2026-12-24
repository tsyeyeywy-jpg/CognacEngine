//! Two versions of a program side by side in one scene.
//!
//! What a change of the translation is worth cannot be read off two runs: the
//! scene, the hour and the card's heat differ by more than the change. Here a
//! folder of host programs (`<hash>.dxil`, the program's 16 hex digits)
//! stands in for the translations of the same programs while the title runs:
//! `monitor lab <name>` reads `<base>/<name>` ([`base`]), workers make the second
//! pipelines of those the title draws with, and `monitor lab_mode` picks:
//! 0 the title's as they are, 1 the second ones, 2 the two by turns, a frame
//! each. By turns, with the card's times on (`monitor card_times 1`), each
//! pipeline's work goes under two names, the second one's ending in [`MARK`],
//! and [`report`] writes the pairs.
//!
//! Off (the default) it costs one load of a byte a bind.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicPtr, AtomicU8, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

use super::host::{GraphicsState, HostPipeline};
use super::{Shader, Translated};

/// The end of the name of a second pipeline's work.
pub(crate) const MARK: &str = " [2nd]";

static MODE: AtomicU8 = AtomicU8::new(0);
/// The number of the set in use; 0 while none is.
static SET: AtomicU32 = AtomicU32::new(0);
/// Asked for, made, refused.
static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

struct Set {
    number: u32,
    codes: HashMap<String, Vec<u8>>,
}

fn set() -> std::sync::MutexGuard<'static, Option<Arc<Set>>> {
    static IN_USE: Mutex<Option<Arc<Set>>> = Mutex::new(None);
    IN_USE.lock().unwrap_or_else(|e| e.into_inner())
}

/// A pipeline's second one: the set it was last asked for in, and the one made.
#[derive(Default)]
pub(super) struct Second {
    asked: AtomicU32,
    /// (Never freed: lists in flight use it, and there are a few hundred.)
    made: AtomicPtr<(u32, HostPipeline)>,
}

/// Where the sets are: `COGNAC_SHADER_LAB`, else `shader-lab` beside the
/// replacements.
pub(crate) fn base() -> PathBuf {
    std::env::var_os("COGNAC_SHADER_LAB").map(PathBuf::from).unwrap_or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.join("shader-lab")))
            .unwrap_or_else(|| "shader-lab".into())
    })
}

/// `monitor lab <name>`: the set in use from now on; an empty one (or no
/// folder) takes it out.
pub(crate) fn choose(name: &str) -> bool {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let plain = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    let mut codes = HashMap::new();
    if plain && let Ok(dir) = std::fs::read_dir(base().join(name)) {
        for file in dir.flatten().map(|e| e.path()) {
            let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if file.extension().is_some_and(|e| e == "dxil") && stem.len() == 16 && let Ok(code) = std::fs::read(&file) {
                codes.insert(stem.to_owned(), code);
            }
        }
    }
    let programs = codes.len();
    let number = if programs == 0 { 0 } else { NUMBER.fetch_add(1, Relaxed) + 1 };
    COUNTS.iter().for_each(|c| c.store(0, Relaxed));
    *set() = (programs != 0).then(|| Arc::new(Set { number, codes }));
    SET.store(number, Release);
    tracing::info!(name, programs, "shader lab: the set in use");
    programs != 0
}

/// `monitor lab_mode <0|1|2>`.
pub(crate) fn mode(value: &str) -> bool {
    let Ok(mode @ 0..=2) = value.parse::<u8>() else { return false };
    MODE.store(mode, Relaxed);
    true
}

/// The pipeline a bind uses, of `base` and its second one.
pub(super) fn pick<'a>(
    base: &'a HostPipeline,
    second: &'a Second,
    shaders: &[Arc<Shader>],
    graphics: &Option<Arc<GraphicsState>>,
) -> &'a HostPipeline {
    let mode = MODE.load(Relaxed);
    if mode == 0 {
        return base;
    }
    let number = SET.load(Acquire);
    if number == 0 {
        return base;
    }
    if second.asked.load(Relaxed) != number && second.asked.swap(number, AcqRel) != number {
        ask(second, number, shaders, graphics);
    }
    if mode == 2 && crate::frame::current() & 1 == 0 {
        return base;
    }
    // SAFETY: null or a leaked box ([`Second::made`]).
    match unsafe { second.made.load(Acquire).as_ref() } {
        Some((made, second)) if *made == number => second,
        _ => base,
    }
}

struct Job {
    number: u32,
    shaders: Vec<Arc<Shader>>,
    graphics: Option<Arc<GraphicsState>>,
    second: *const Second,
}
// SAFETY: a `Second` is in a `Pending` that lives as long as the run keeps its
// pipeline ([`ask`] takes a reference of the title's own pipelines, which
// `make::shared` holds for good); its fields are atomic.
unsafe impl Send for Job {}

/// Two workers make the second pipelines, away from the title's threads.
fn ask(second: &Second, number: u32, shaders: &[Arc<Shader>], graphics: &Option<Arc<GraphicsState>>) {
    let Some(set) = set().clone().filter(|s| s.number == number) else { return };
    if !shaders.iter().any(|s| set.codes.contains_key(&s.hash)) {
        return;
    }
    COUNTS[0].fetch_add(1, Relaxed);
    static JOBS: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
    let jobs = JOBS.get_or_init(|| {
        let (send, take) = mpsc::channel::<Job>();
        let take = Arc::new(Mutex::new(take));
        for _ in 0..4 {
            let take = take.clone();
            let _ = std::thread::Builder::new().name("shader lab".into()).spawn(move || {
                loop {
                    let next = take.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(job) = next else { return };
                    work(job);
                }
            });
        }
        send
    });
    let _ = jobs.send(Job { number, shaders: shaders.to_vec(), graphics: graphics.clone(), second });
}

fn work(job: Job) {
    if SET.load(Acquire) != job.number {
        return;
    }
    let Some(set) = set().clone().filter(|s| s.number == job.number) else { return };
    let made = job
        .shaders
        .iter()
        .map(|s| match set.codes.get(&s.hash) {
            Some(code) => with_code(s, code),
            None => Some(s.clone()),
        })
        .collect::<Option<Vec<_>>>()
        .and_then(|shaders| HostPipeline::new(&shaders, job.graphics.as_deref(), false));
    let Some(made) = made else {
        COUNTS[2].fetch_add(1, Relaxed);
        return;
    };
    let _ = made.card_name.set(Box::leak(format!("{}{MARK}", crate::cardzones::name_of(&made)).into_boxed_str()));
    COUNTS[1].fetch_add(1, Relaxed);
    // SAFETY: see [`Job`].
    unsafe { &*job.second }.made.store(Box::into_raw(Box::new((job.number, made))), Release);
}

/// `shader` with other host code; its bindings are the translation's.
fn with_code(shader: &Arc<Shader>, code: &[u8]) -> Option<Arc<Shader>> {
    let t = shader.translated()?;
    let mut host = t.host.clone();
    host.dxil = code.to_vec();
    let translated = OnceLock::new();
    let _ = translated.set(Some(Translated {
        host,
        used: t.used.clone(),
        stores: t.stores,
        stores_by_address: t.stores_by_address,
        stores_images: t.stores_images,
        threads: t.threads,
        replaced: t.replaced,
    }));
    Some(Arc::new(Shader {
        stage: shader.stage,
        hash: shader.hash.clone(),
        container: shader.container.clone(),
        translated,
        quad: OnceLock::new(),
    }))
}

/// The pairs of one report of the card's times: `sums` as (name, ms, stretches).
/// Each pair is a line of the log's file `shader-lab.txt` (beside the sets):
/// the set, the ms a stretch of the first and the second, the stretches of
/// each, the name. The totals go to the log.
pub(crate) fn report(sums: &[(String, f64, u64)]) {
    let number = SET.load(Relaxed);
    if MODE.load(Relaxed) != 2 || number == 0 {
        return;
    }
    let of: HashMap<&str, (f64, u64)> = sums.iter().map(|(n, ms, k)| (n.as_str(), (*ms, *k))).collect();
    let seen: HashSet<&str> = of.keys().filter_map(|n| n.strip_suffix(MARK)).collect();
    let mut text = String::new();
    let (mut first, mut second, mut pairs) = (0.0, 0.0, 0);
    for name in seen {
        let (Some(&(a, na)), Some(&(b, nb))) = (of.get(name), of.get(format!("{name}{MARK}").as_str())) else { continue };
        if na == 0 || nb == 0 {
            continue;
        }
        let (a, b) = (a / na as f64, b / nb as f64);
        use std::fmt::Write;
        let _ = writeln!(text, "{number}\t{a:.5}\t{b:.5}\t{na}\t{nb}\t{name}");
        first += a;
        second += b;
        pairs += 1;
    }
    if pairs > 0
        && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(base().join("shader-lab.txt"))
    {
        let _ = std::io::Write::write_all(&mut file, text.as_bytes());
    }
    tracing::info!(
        pairs,
        asked = COUNTS[0].load(Relaxed),
        made = COUNTS[1].load(Relaxed),
        refused = COUNTS[2].load(Relaxed),
        "shader lab: one stretch of each pair: {first:.3} ms as they are, {second:.3} ms the second ones"
    );
}
