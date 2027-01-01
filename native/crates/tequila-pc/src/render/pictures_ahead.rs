//! The pictures the engine makes all at once when play begins, made while it still loads.
//!
//! When the loading screen goes, the engine does something with nearly all of its targets in one frame: about 336 textures, 960 MiB at 1600x900, which
//! take the driver 0.8 to 1.4 ms each. That one frame took 220 to 430 ms. They are the same ones in every run with the same settings. So what they
//! were is kept in a file, and in the next run a thread makes them while the loading screen shows. Each is made by the same call with the same
//! arguments, is given out once and holds what a fresh one holds. One that nobody came for goes back to the card.
//!
//! The same goes for the few it makes in the minutes after that, up to 16 in one frame where a scene cuts to another place (13 to 24 ms): they are a
//! list of their own, which is kept for as long as it took to learn it, and goes at once when the card runs short.
//!
//! `LARP_PC_PICTURES_AHEAD=0`: they are made when they are wanted, as before.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::card;
use super::limit::{self, Pressure};

const HEAD: &str = "congac pictures ahead 2";
/// What is made until then belongs to the start itself. The largest target among it stands for the settings.
const EARLY: u64 = 60;
/// A frame that makes so many bytes is the one the file is for.
const BURST: u64 = 256 << 20;
/// No more than this is made ahead, nor so many.
const MOST: u64 = 2 << 30;
const MOST_OF_THEM: usize = 2048;
/// What nobody came for goes so long after that frame, or after it was made if the frame does not come.
const AFTER: Duration = Duration::from_secs(8);
const IN_VAIN: Duration = Duration::from_secs(180);
/// So long after play began what is made is still noted, and kept ready in the next run.
const LATER: Duration = Duration::from_secs(240);
const MOST_LATER: u64 = 384 << 20;
const MOST_OF_THEM_LATER: usize = 512;
/// The line between the two lists.
const THEN: &str = "later";

/// A texture as the driver is asked for it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Want {
    pub(super) desc: D3D12_RESOURCE_DESC1,
    casts: Vec<DXGI_FORMAT>,
    /// The format and the words of the clear value.
    clear: Option<(DXGI_FORMAT, [u32; 4])>,
    bytes: u64,
}

fn is_depth(desc: &D3D12_RESOURCE_DESC1) -> bool {
    desc.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL.0 != 0
}

fn words(desc: &D3D12_RESOURCE_DESC1, clear: &D3D12_CLEAR_VALUE) -> (DXGI_FORMAT, [u32; 4]) {
    // SAFETY: which of the two it is goes by the flags, as in textures.rs, which made it. (The padding of the depth one is not read.)
    let value = unsafe {
        if is_depth(desc) {
            let d = clear.Anonymous.DepthStencil;
            [d.Depth.to_bits(), d.Stencil.into(), 0, 0]
        } else {
            clear.Anonymous.Color.map(f32::to_bits)
        }
    };
    (clear.Format, value)
}

impl Want {
    fn clear(&self) -> Option<D3D12_CLEAR_VALUE> {
        self.clear.map(|(format, w)| D3D12_CLEAR_VALUE {
            Format: format,
            Anonymous: if is_depth(&self.desc) {
                D3D12_CLEAR_VALUE_0 { DepthStencil: D3D12_DEPTH_STENCIL_VALUE { Depth: f32::from_bits(w[0]), Stencil: w[1] as u8 } }
            } else {
                D3D12_CLEAR_VALUE_0 { Color: w.map(f32::from_bits) }
            },
        })
    }

    fn is(&self, desc: &D3D12_RESOURCE_DESC1, casts: &[DXGI_FORMAT], clear: Option<(DXGI_FORMAT, [u32; 4])>) -> bool {
        self.desc == *desc && self.casts == casts && self.clear == clear
    }

    fn line(&self) -> String {
        let d = &self.desc;
        let mut n = vec![
            self.bytes, d.Dimension.0 as u64, d.Width, d.Height.into(), d.DepthOrArraySize.into(), d.MipLevels.into(), d.Format.0 as u64,
            d.SampleDesc.Count.into(), d.Flags.0 as u32 as u64, self.casts.len() as u64,
        ];
        n.extend(self.casts.iter().map(|f| f.0 as u64));
        if let Some((format, w)) = self.clear {
            n.push(format.0 as u64);
            n.extend(w.map(u64::from));
        }
        n.iter().map(u64::to_string).collect::<Vec<_>>().join(" ")
    }

    fn of_line(line: &str) -> Option<Want> {
        let n: Vec<u64> = line.split(' ').map(|w| w.parse().ok()).collect::<Option<_>>()?;
        let (&[bytes, dimension, width, height, depth, mips, format, samples, flags, casts], rest) = n.split_first_chunk::<10>()?;
        let format_of = |f: u64| i32::try_from(f).ok().filter(|f| (0..=200).contains(f)).map(DXGI_FORMAT);
        let (casts, clear) = rest.split_at_checked(usize::try_from(casts).ok()?)?;
        let clear = match clear {
            [] => None,
            &[format, a, b, c, d] => {
                let w = |v: u64| u32::try_from(v).ok();
                Some((format_of(format)?, [w(a)?, w(b)?, w(c)?, w(d)?]))
            }
            _ => return None,
        };
        Some(Want {
            desc: D3D12_RESOURCE_DESC1 {
                Dimension: D3D12_RESOURCE_DIMENSION(i32::try_from(dimension).ok().filter(|d| (2..=4).contains(d))?),
                Width: width,
                Height: u32::try_from(height).ok()?,
                DepthOrArraySize: u16::try_from(depth).ok()?,
                MipLevels: u16::try_from(mips).ok()?,
                Format: format_of(format)?,
                SampleDesc: DXGI_SAMPLE_DESC { Count: u32::try_from(samples).ok()?, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
                Flags: D3D12_RESOURCE_FLAGS(u32::try_from(flags).ok()? as i32),
                ..Default::default()
            },
            casts: casts.iter().map(|&f| format_of(f)).collect::<Option<_>>()?,
            clear,
            bytes,
        })
    }
}

/// Which settings a list is for: the size of the largest target of the start, and whether rays are traced.
type Of = (u64, u32, bool);

/// What play begins with, and what is made in the minutes after.
#[derive(Clone, Debug, Default, PartialEq)]
struct Lists {
    first: Vec<Want>,
    later: Vec<Want>,
}

fn written(of: Of, lists: &Lists) -> String {
    let mut text = format!("{HEAD}\n{} {} {}\n", of.0, of.1, u8::from(of.2));
    let first = lists.first.iter().map(Want::line);
    let later = lists.later.iter().map(Want::line);
    for line in first.chain([THEN.into()]).chain(later) {
        text.push_str(&line);
        text.push('\n');
    }
    text
}

/// Nothing if any of it is not as it was written.
fn read(text: &str) -> Option<(Of, Lists)> {
    let mut lines = text.lines();
    if lines.next()? != HEAD {
        return None;
    }
    let mut of = lines.next()?.split(' ');
    let of = (of.next()?.parse().ok()?, of.next()?.parse().ok()?, of.next()? == "1");
    let mut parted = false;
    let first = lines.by_ref().take_while(|&line| {
        parted = line == THEN;
        !parted
    });
    let first: Vec<Want> = first.map(Want::of_line).collect::<Option<_>>()?;
    let later: Vec<Want> = lines.map(Want::of_line).collect::<Option<_>>()?;
    let fits = |wants: &[Want], many: usize, bytes: u64| {
        wants.len() <= many && wants.iter().try_fold(0u64, |sum, w| sum.checked_add(w.bytes)).is_some_and(|sum| sum <= bytes)
    };
    (parted && fits(&first, MOST_OF_THEM, MOST) && fits(&later, MOST_OF_THEM_LATER, MOST_LATER)).then_some((of, Lists { first, later }))
}

#[derive(Default)]
struct Book {
    largest: (u64, u32),
    /// Made since [`EARLY`], and the bytes of this frame alone.
    since: Vec<Want>,
    now: u64,
    /// Once that frame has been: what it is all for, with what was made since.
    begun: Option<(Instant, Of, Lists)>,
    later_bytes: u64,
}

struct Shared {
    device: ID3D12Device10,
    /// (`true`: one of the later list.)
    ready: Mutex<Vec<(Want, ID3D12Resource, bool)>>,
    /// How many are there: nobody takes the lock for none.
    left: AtomicUsize,
    made: AtomicU64,
    used: AtomicU64,
    stop: AtomicBool,
    burst: Mutex<Option<Instant>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) struct Ahead {
    path: PathBuf,
    rays: bool,
    shared: Arc<Shared>,
    book: Mutex<Book>,
    /// The time for it is over: nothing is noted any more.
    over: AtomicBool,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Ahead {
    pub(super) fn new(device: ID3D12Device10, folder: &Path, rays: bool) -> Self {
        Ahead {
            path: folder.join("pictures-ahead.txt"),
            rays,
            shared: Arc::new(Shared {
                device,
                ready: Mutex::default(),
                left: AtomicUsize::new(0),
                made: AtomicU64::new(0),
                used: AtomicU64::new(0),
                stop: AtomicBool::new(false),
                burst: Mutex::default(),
            }),
            book: Mutex::default(),
            over: AtomicBool::new(false),
            worker: Mutex::default(),
        }
    }

    /// One that was made ahead, if there is just such a one.
    pub(super) fn take(&self, desc: &D3D12_RESOURCE_DESC1, casts: &[DXGI_FORMAT], clear: Option<&D3D12_CLEAR_VALUE>) -> Option<ID3D12Resource> {
        if self.shared.left.load(Acquire) == 0 {
            return None;
        }
        let clear = clear.map(|c| words(desc, c));
        let mut ready = lock(&self.shared.ready);
        let i = ready.iter().position(|(w, ..)| w.is(desc, casts, clear))?;
        let (_, resource, _) = ready.swap_remove(i);
        self.shared.left.store(ready.len(), Release);
        self.shared.used.fetch_add(1, Relaxed);
        Some(resource)
    }

    /// Whether it is still to be told of what is made.
    pub(super) fn listens(&self) -> bool {
        !self.over.load(Relaxed)
    }

    /// One was made or taken.
    pub(super) fn made(&self, desc: &D3D12_RESOURCE_DESC1, casts: &[DXGI_FORMAT], clear: Option<&D3D12_CLEAR_VALUE>, bytes: u64, frame: u64) {
        if !self.listens() {
            return;
        }
        let mut book = lock(&self.book);
        if frame < EARLY {
            let of = |(w, h): (u64, u32)| w * u64::from(h);
            let size = (desc.Width, desc.Height);
            if desc.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET.0 != 0 && (of(size), size) > (of(book.largest), book.largest) {
                book.largest = size;
            }
            return;
        }
        let clear = clear.map(|c| words(desc, c));
        let want = || Want { desc: *desc, casts: casts.to_vec(), clear, bytes };
        let sum = book.later_bytes.saturating_add(bytes);
        if let Some((_, _, lists)) = &mut book.begun {
            if lists.later.len() < MOST_OF_THEM_LATER && sum <= MOST_LATER {
                lists.later.push(want());
                book.later_bytes = sum;
            }
            return;
        }
        book.now += bytes;
        if book.since.len() < MOST_OF_THEM {
            book.since.push(want());
        }
    }

    /// At the end of a frame.
    pub(super) fn frame(&self, frame: u64) {
        if !self.listens() {
            return;
        }
        let mut book = lock(&self.book);
        let of = (book.largest.0, book.largest.1, self.rays);
        if frame == EARLY {
            drop(book);
            self.begin(of);
            return;
        }
        if let Some((since, ..)) = &book.begun {
            if since.elapsed() >= LATER {
                self.over.store(true, Relaxed);
                if let Some((_, of, lists)) = book.begun.take() {
                    drop(book);
                    let used = self.shared.used.load(Relaxed);
                    tracing::info!("PC renderer: {} more pictures of the engine's were made since play began; {used} in all were made ahead", lists.later.len());
                    self.keep(of, lists);
                }
            }
            return;
        }
        if std::mem::take(&mut book.now) < BURST {
            return;
        }
        let first = std::mem::take(&mut book.since);
        book.begun = Some((Instant::now(), of, Lists { first: first.clone(), later: Vec::new() }));
        drop(book);
        *lock(&self.shared.burst) = Some(Instant::now());
        let [made, used] = [&self.shared.made, &self.shared.used].map(|n| n.load(Relaxed));
        tracing::info!("PC renderer: play begins with {} pictures of the engine's, {used} of the {made} made ahead among them", first.len());
        // (Whoever leaves before the later ones are known keeps those of the run before.)
        let later = self.known(of).unwrap_or_default().later;
        self.keep(of, Lists { first, later });
    }

    /// What the file has for these settings.
    fn known(&self, of: Of) -> Option<Lists> {
        let (its, lists) = read(&std::fs::read_to_string(&self.path).ok()?)?;
        (its == of).then_some(lists)
    }

    fn keep(&self, of: Of, lists: Lists) {
        let path = self.path.clone();
        let write = move || {
            let text = written(of, &lists);
            if read(&text).is_none() || std::fs::read_to_string(&path).is_ok_and(|now| now == text) {
                return;
            }
            let beside = path.with_extension("new");
            if let Err(why) = std::fs::write(&beside, text).and_then(|()| std::fs::rename(&beside, &path)) {
                tracing::warn!("PC renderer: what play begins with is not kept in {}: {why}", path.display());
            }
        };
        let _ = std::thread::Builder::new().name("pc-pictures-list".into()).spawn(write);
    }

    fn begin(&self, of: Of) {
        let Some((its, lists)) = std::fs::read_to_string(&self.path).ok().and_then(|text| read(&text)) else { return };
        if its != of {
            tracing::info!("PC renderer: the pictures play begins with are known for {its:?}, and this is {of:?}: they are made when they are wanted");
            return;
        }
        let shared = self.shared.clone();
        match std::thread::Builder::new().name("pc-pictures-ahead".into()).spawn(move || shared.work(lists)) {
            Ok(worker) => *lock(&self.worker) = Some(worker),
            Err(why) => tracing::warn!("PC renderer: no thread to make pictures ahead: {why}"),
        }
    }

    /// The card has no memory left: these go first.
    pub(super) fn release(&self) {
        self.shared.stop.store(true, Release);
        self.shared.empty();
    }
}

impl Shared {
    fn empty(&self) -> usize {
        self.end(|_| true)
    }

    /// Those go for which `goes` says so of whether they are later ones.
    fn end(&self, goes: impl Fn(bool) -> bool) -> usize {
        let gone: Vec<_> = {
            let mut ready = lock(&self.ready);
            let gone = ready.extract_if(.., |one| goes(one.2)).collect();
            self.left.store(ready.len(), Release);
            gone
        };
        gone.len()
    }

    fn work(&self, lists: Lists) {
        let began = Instant::now();
        let begun = || *lock(&self.burst);
        let short = || card::short() || limit::pressure() == Pressure::Tight;
        let first = lists.first.into_iter().map(|w| (w, false));
        for (want, later) in first.chain(lists.later.into_iter().map(|w| (w, true))) {
            let playing = begun().is_some();
            if self.stop.load(Acquire) || short() {
                break;
            }
            if playing && !later {
                continue;
            }
            let Ok(Some(resource)) = super::textures::committed(&self.device, &want.desc, &want.casts, want.clear().as_ref(), true) else { break };
            let mut ready = lock(&self.ready);
            ready.push((want, resource, later));
            self.left.store(ready.len(), Release);
            drop(ready);
            self.made.fetch_add(1, Relaxed);
            // (Whoever loads asks the same driver. In play one a frame is enough.)
            std::thread::sleep(Duration::from_millis(if playing { 40 } else { 1 }));
        }
        tracing::info!("PC renderer: {} pictures made ahead in {:.1} s", self.made.load(Relaxed), began.elapsed().as_secs_f32());
        let told = |left: usize| {
            if left > 0 {
                tracing::info!("PC renderer: {left} pictures made ahead were wanted by nobody and went");
            }
        };
        let mut first_gone = false;
        while !self.stop.load(Acquire) && !short() {
            match begun().map(|b| b.elapsed()) {
                None if began.elapsed() >= IN_VAIN => break,
                Some(since) if since >= LATER => break,
                Some(since) if since >= AFTER && !first_gone => {
                    first_gone = true;
                    told(self.end(|later| !later));
                }
                _ => {}
            }
            if first_gone && self.left.load(Acquire) == 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        told(self.empty());
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.shared.stop.store(true, Release);
        if let Some(worker) = lock(&self.worker).take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wants() -> Vec<Want> {
        let desc = |format, flags: D3D12_RESOURCE_FLAGS| D3D12_RESOURCE_DESC1 {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 160,
            Height: 90,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: flags,
            ..Default::default()
        };
        vec![
            Want { desc: desc(DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS), casts: Vec::new(), clear: None, bytes: 1 << 17 },
            Want {
                desc: desc(DXGI_FORMAT_R8G8B8A8_UNORM, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET),
                casts: vec![DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_UNORM],
                clear: Some((DXGI_FORMAT_R8G8B8A8_UNORM, [0f32, 0.5, 1.0, -0.0].map(f32::to_bits))),
                bytes: 1 << 16,
            },
            Want {
                desc: desc(DXGI_FORMAT_R32G8X24_TYPELESS, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
                casts: Vec::new(),
                clear: Some((DXGI_FORMAT_D32_FLOAT_S8X24_UINT, [1f32.to_bits(), 7, 0, 0])),
                bytes: 1 << 17,
            },
        ]
    }

    #[test]
    fn the_list_comes_back_as_it_was_written_or_not_at_all() {
        let of = (1600, 900, true);
        let lists = || Lists { first: wants(), later: wants()[1..].to_vec() };
        let text = written(of, &lists());
        assert_eq!(read(&text), Some((of, lists())));
        assert_eq!(read(&text.replace("ahead 2", "ahead 1")), None);
        assert_eq!(read(&text.replace("later\n", "")), None);
        assert!(!read(&text[..text.len() - 4]).is_some_and(|(_, l)| l == lists()));
        assert_eq!(read(&format!("{text}what\n")), None);
        assert_eq!(read(""), None);
        let much = |bytes| {
            let mut wants = wants();
            wants[0].bytes = bytes;
            wants
        };
        assert_eq!(read(&written(of, &Lists { first: much(MOST), later: Vec::new() })), None);
        assert_eq!(read(&written(of, &Lists { first: much(u64::MAX), later: Vec::new() })), None);
        assert_eq!(read(&written(of, &Lists { first: Vec::new(), later: much(MOST_LATER) })), None);
    }

    #[test]
    fn a_clear_value_is_the_same_after_the_file() {
        for want in wants() {
            assert_eq!(want.clear().map(|c| words(&want.desc, &c)), want.clear);
        }
    }

    /// The first run learns them, the second has them ready, gives each out once, and nobody gets one that is another.
    #[test]
    fn the_second_run_has_what_the_first_one_made() {
        let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
        let device: ID3D12Device10 = windows::core::Interface::cast(&gpu.device).unwrap();
        let folder = std::env::temp_dir().join(format!("congac-pictures-ahead-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let play = |ahead: &Ahead| {
            for want in wants() {
                ahead.made(&want.desc, &want.casts, want.clear().as_ref(), BURST, EARLY + 1);
            }
            ahead.frame(EARLY + 1);
        };
        let first = Ahead::new(device.clone(), &folder, false);
        first.frame(EARLY);
        play(&first);
        let list = folder.join("pictures-ahead.txt");
        let until = Instant::now() + Duration::from_secs(5);
        while !list.exists() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        let second = Ahead::new(device.clone(), &folder, false);
        second.frame(EARLY);
        while second.shared.left.load(Acquire) < 3 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        let all = wants();
        let other = D3D12_RESOURCE_DESC1 { Width: 161, ..all[0].desc };
        assert!(second.take(&other, &[], None).is_none());
        assert!(second.take(&all[1].desc, &all[1].casts, None).is_none(), "another clear value");
        for want in &all {
            let got = second.take(&want.desc, &want.casts, want.clear().as_ref()).expect("made ahead");
            // SAFETY: a plain question about a live texture.
            let desc = unsafe { got.GetDesc() };
            assert_eq!((desc.Width, desc.Height, desc.Format, desc.Flags), (want.desc.Width, want.desc.Height, want.desc.Format, want.desc.Flags));
            assert!(second.take(&want.desc, &want.casts, want.clear().as_ref()).is_none(), "given out once");
        }
        let third = Ahead::new(device, &folder, true);
        third.frame(EARLY);
        assert!(lock(&third.worker).is_none(), "the list is of other settings");
        drop((first, second, third));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
