//! One line each few seconds of what the frame is made of now, for who reads
//! the log while the title runs (the launcher's overview):
//!
//! ```text
//! state now: render=1536x864 output=2560x1440 upscaler=dlss rays=on neural=on neural_runs=31
//! dlss_runs=124 dlss_resets=0 fps=24.7 draws=3120 frame_ms=40.5 gpu_ms=38.9 cpu_ms=22.0 vram_mb=6310 vram_budget_mb=11345 ram_mb=14020 commit_mb=20110
//! faults_s=1800 step=3 neural_ms=11.2 gpu_others_ms=1.2 gpu_mhz=1890 gpu_c=71 gpu_w=168 gpu_held=power-limit limit=gpu
//! ```
//!
//! Every figure is measured over the time since the line before; one that
//! could not be is `na`. `gpu_ms` is the 3D engine's running time of this
//! process spread over the frames, `cpu_ms` the busiest thread's (the longest
//! chain of the frame's work on the processor, not the sum of all threads).
//! `dlss_resets` are the evaluations of DLSS that began without a history: with many of them the picture is soft and
//! flickers whatever the preset, for it is made of one frame alone.
//! `step` is the step of the profile that holds a frame time, `neural_ms` one evaluation of the model as last timed.
//! `gpu_others_ms` is what other programs had of the 3D engine meanwhile, the
//! desktop's own pictures among them: the title stood for it.
//! `gpu_held` is what the card's driver says holds its clock down at that
//! moment (`no`: nothing), so that a slow stretch of a hot card is not taken
//! for a slow scene.
//!
//! A thread of ours makes it: listing the title's threads and asking the
//! driver take a fraction of a millisecond to some, which no frame waits for.

use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

use windows::Win32::Foundation::LUID;

use super::sensors::Sensors;

/// What the frame-rate line had for the same stretch: frames a second,
/// milliseconds a frame, draws a frame (under a thousand is a menu or a load).
type Rate = (f64, f64, f64);

/// Asks for a line about the stretch that has just ended.
pub(crate) fn report(fps: f64, ms: f64, draws: f64) {
    static TO: OnceLock<Option<Sender<Rate>>> = OnceLock::new();
    let to = TO.get_or_init(|| {
        let host = crate::host::host_if_initialized()?;
        // SAFETY: a plain query of the device.
        let luid = unsafe { host.device.GetAdapterLuid() };
        let (to, from) = channel::<Rate>();
        let run = move || {
            let mut sensors = Sensors::new(LUID { LowPart: luid.LowPart, HighPart: luid.HighPart });
            let mut neural = crate::nr::standing().runs;
            let mut dlss = crate::dlss::runs();
            sensors.read(true, false);
            // (The first stretch began before the first reading.)
            let _ = from.recv();
            sensors.read(true, false);
            let mut asked_who: Option<std::time::Instant> = None;
            while let Ok(rate) = from.recv() {
                sensors.read(true, false);
                let runs = crate::nr::standing().runs;
                let evaluated = crate::dlss::runs();
                let since = [0, 1].map(|n| evaluated[n] - dlss[n]);
                tracing::info!("{}", line(rate, &now(&sensors, runs - neural, since)));
                (neural, dlss) = (runs, evaluated);
                // Who it is, once a minute at most and for a twentieth of the card's time and more.
                if sensors.engines.is_some_and(|e| e.others > e.over_ms * 0.05)
                    && asked_who.is_none_or(|at| at.elapsed().as_secs() >= 60)
                {
                    asked_who = Some(std::time::Instant::now());
                    let who = sensors.who_else(std::time::Duration::from_millis(1000));
                    let named: Vec<String> = who.iter().map(|(name, share)| format!("{name} {:.0}%", share * 100.0)).collect();
                    let named = if named.is_empty() { "none alone a twentieth, or the system's own".to_owned() } else { named.join(", ") };
                    tracing::info!("the card's 3D engine for other programs, of the time: {named}");
                }
                if let Some(threads) = sensors.threads.as_ref().filter(|t| !t.top.is_empty()) {
                    tracing::info!("{}", busy(threads, rate.1));
                }
            }
        };
        std::thread::Builder::new().name("larp-state".into()).spawn(run).ok().map(|_| to)
    });
    if let Some(to) = to {
        let _ = to.send((fps, ms, draws));
    }
}

/// What is read beside the frame rate.
#[derive(Clone, Debug, Default)]
struct Now {
    /// Render width and height, output width and height, where an upscaler of ours runs.
    sizes: Option<[u32; 4]>,
    upscaler: &'static str,
    rays: &'static str,
    /// Asked for; aside for a slow stretch; frames evaluated in the stretch.
    neural: (bool, bool, u64),
    /// DLSS's evaluations in the stretch, and those without a history.
    dlss: [u64; 2],
    /// The 3D engine's and the busiest thread's share of the time, the card's load in percent.
    gpu: Option<f32>,
    others: Option<f32>,
    cpu: Option<f32>,
    load: Option<f32>,
    /// In use and the budget, in bytes.
    vram: Option<(u64, u64)>,
    ram: (u64, u64),
    faults: Option<f32>,
    /// The profile's step and the model's last timed evaluation, ms.
    step: u8,
    model: Option<f32>,
    cap: Option<f32>,
    /// The card's clock (MHz), temperature (°C) and power (W), and what holds the clock down.
    card: [Option<f32>; 3],
    held: Option<&'static str>,
}

fn now(s: &Sensors, runs: u64, dlss: [u64; 2]) -> Now {
    let neural = crate::nr::standing();
    Now {
        sizes: crate::dlss::overlay_sizes(),
        upscaler: match crate::dlss::upscaler() {
            0 => "title",
            1 => "dlss",
            2 => "fsr",
            _ => "dittosr",
        },
        rays: crate::rt::asked(),
        neural: (neural.asked && neural.there, neural.paused, runs),
        dlss,
        gpu: s.engines.map(|e| (e.graphics / e.over_ms).clamp(0.0, 1.0)),
        others: s.engines.map(|e| (e.others / e.over_ms).clamp(0.0, 1.0)),
        cpu: s.threads.as_ref().and_then(|t| t.busiest.as_ref()).map(|b| b.1),
        load: s.card.load,
        vram: crate::cardmem::last_figures().map(|f| (f.used, f.budget)),
        ram: (s.memory.resident, s.memory.commit),
        faults: s.faults_a_second,
        step: crate::frame::quality_step(),
        model: neural.model_ms.filter(|_| neural.asked && neural.there),
        cap: super::cap(),
        card: [s.card.core_mhz, s.card.celsius, s.card.watts],
        held: s.card.held.map(|(what, _)| what),
    }
}

/// What holds the frame rate, said only where two measures agree.
fn limit(n: &Now, ms: f64) -> &'static str {
    let (Some(gpu), Some(cpu)) = (n.gpu, n.cpu) else { return "na" };
    let capped = n.cap.is_some_and(|cap| (ms - 1000.0 / f64::from(cap)).abs() < 1000.0 / f64::from(cap) * 0.04);
    if gpu >= 0.90 && n.load.is_none_or(|l| l >= 90.0) {
        "gpu"
    } else if cpu >= 0.90 && gpu < 0.85 {
        "cpu"
    } else if capped && cpu < 0.90 {
        "cap"
    } else {
        "unclear"
    }
}

/// The busiest threads, by the milliseconds of a processor each takes a frame of `ms`.
fn busy(threads: &super::sensors::Threads, ms: f64) -> String {
    let named: Vec<String> = threads.top.iter().map(|(name, share)| format!("{name} {:.1}", f64::from(*share) * ms)).collect();
    format!("threads now, ms of a processor a frame: {}; all {} together {:.1} processors", named.join(", "), threads.all, threads.sum)
}

fn line((fps, ms, draws): Rate, n: &Now) -> String {
    let or = |v: Option<String>| v.unwrap_or_else(|| "na".into());
    let size = |i: usize| or(n.sizes.map(|s| format!("{}x{}", s[i], s[i + 1])));
    let mb = |v: u64| v >> 20;
    let (asked, aside, runs) = n.neural;
    format!(
        "state now: render={} output={} upscaler={} rays={} neural={} neural_runs={runs} \
         dlss_runs={} dlss_resets={} fps={fps:.1} draws={draws:.0} frame_ms={ms:.1} \
         gpu_ms={} cpu_ms={} vram_mb={} vram_budget_mb={} ram_mb={} commit_mb={} faults_s={} step={} neural_ms={} \
         gpu_others_ms={} gpu_mhz={} gpu_c={} gpu_w={} gpu_held={} limit={}",
        size(0),
        size(2),
        n.upscaler,
        if n.rays.is_empty() { "off" } else { n.rays },
        if !asked { "off" } else if aside { "aside" } else { "on" },
        n.dlss[0],
        n.dlss[1],
        or(n.gpu.map(|g| format!("{:.1}", f64::from(g) * ms))),
        or(n.cpu.map(|c| format!("{:.1}", f64::from(c) * ms))),
        or(n.vram.map(|v| mb(v.0).to_string())),
        or(n.vram.map(|v| mb(v.1).to_string())),
        mb(n.ram.0),
        mb(n.ram.1),
        or(n.faults.map(|f| format!("{f:.0}"))),
        n.step,
        or(n.model.map(|ms| format!("{ms:.1}"))),
        or(n.others.map(|g| format!("{:.1}", f64::from(g) * ms))),
        or(n.card[0].map(|v| format!("{v:.0}"))),
        or(n.card[1].map(|v| format!("{v:.0}"))),
        or(n.card[2].map(|v| format!("{v:.0}"))),
        match n.held {
            Some(what) => what.to_ascii_lowercase().replace(' ', "-"),
            // (No clock read: nothing is known of what holds it.)
            None => if n.card[0].is_some() { "no" } else { "na" }.into(),
        },
        limit(n, ms),
    )
}

#[test]
fn the_busiest_threads_are_named_with_their_time_a_frame() {
    let top = vec![("title-render".to_owned(), 0.8), ("#4711".to_owned(), 0.25)];
    let threads = super::sensors::Threads { all: 140, sum: 9.36, top, ..Default::default() };
    assert_eq!(
        busy(&threads, 50.0),
        "threads now, ms of a processor a frame: title-render 40.0, #4711 12.5; all 140 together 9.4 processors"
    );
}

#[test]
fn a_line_has_what_was_measured_and_says_what_was_not() {
    let mut n = Now {
        sizes: Some([1536, 864, 2560, 1440]),
        upscaler: "dlss",
        rays: "on",
        neural: (true, false, 31),
        dlss: [124, 2],
        gpu: Some(0.96),
        others: Some(0.02),
        cpu: Some(0.5),
        load: Some(98.0),
        vram: Some((6310 << 20, 11345 << 20)),
        ram: (14020 << 20, 20110 << 20),
        faults: Some(1800.0),
        step: 3,
        model: Some(11.23),
        cap: Some(25.0),
        card: [Some(1755.0), Some(83.4), Some(165.0)],
        held: Some("Temperature limit"),
    };
    assert_eq!(
        line((24.0, 41.7, 3120.0), &n),
        "state now: render=1536x864 output=2560x1440 upscaler=dlss rays=on neural=on neural_runs=31 \
         dlss_runs=124 dlss_resets=2 fps=24.0 draws=3120 frame_ms=41.7 \
         gpu_ms=40.0 cpu_ms=20.9 vram_mb=6310 vram_budget_mb=11345 ram_mb=14020 commit_mb=20110 faults_s=1800 step=3 neural_ms=11.2 \
         gpu_others_ms=0.8 gpu_mhz=1755 gpu_c=83 gpu_w=165 gpu_held=temperature-limit limit=gpu"
    );
    n.rays = "reflections";
    assert!(line((20., 50., 6400.), &n).contains("rays=reflections "));
    // At the cap with the card not full it is the cap; a busy thread and an idle card, the processor.
    n.gpu = Some(0.7);
    assert_eq!(limit(&n, 40.0), "cap");
    n.cpu = Some(0.97);
    assert_eq!(limit(&n, 55.0), "cpu");
    n.cpu = Some(0.6);
    assert_eq!(limit(&n, 55.0), "unclear");
    let none = line((60.0, 16.7, 14.0), &Now { upscaler: "title", ..Now::default() });
    assert!(none.contains(" step=0 neural_ms=na ") && none.contains("render=na output=na upscaler=title rays=off neural=off") && none.ends_with("limit=na"), "{none}");
}
