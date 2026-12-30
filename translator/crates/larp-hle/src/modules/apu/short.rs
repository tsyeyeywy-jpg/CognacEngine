//! Per-worker short Opus clip PCM cache (ported from PengVIn's `apu/short.rs`).
//!
//! Repeating short sound effects (footsteps, impacts, gunshots, UI clicks;
//! up to 8 packets of <= 960 frames) are decoded once and replayed directly
//! from cached float PCM on subsequent activations. Bit-identical output,
//! zero locks (lives in per-worker `thread_local!`).

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use super::Decoder;

const SLOTS: usize = 128;
const PROBES: usize = 8;
const PACKETS: usize = 8;
const MAX_CACHED_FRAMES: usize = 960;

struct Packet {
    data: Box<[u8]>,
    pcm: Box<[f32]>,
    frames: usize,
}

#[derive(Default)]
pub(super) struct Clip {
    channels: usize,
    packets: Vec<Packet>,
}

#[derive(Default)]
enum Slot {
    #[default]
    Empty,
    Recording(Clip),
    Ready(Rc<Clip>),
}

#[derive(Default)]
pub(super) enum History {
    #[default]
    Start,
    Recording(usize),
    Playing(Rc<Clip>, usize),
    Live,
}

pub(super) struct Clips(Vec<Slot>);

impl Clips {
    pub(super) fn new() -> Self {
        Self((0..SLOTS).map(|_| Slot::Empty).collect())
    }

    pub(super) fn finish(&mut self, history: &mut History) {
        if let History::Recording(i) = std::mem::take(history)
            && let Slot::Recording(clip) = std::mem::take(&mut self.0[i])
        {
            if !clip.packets.is_empty() {
                self.0[i] = Slot::Ready(Rc::new(clip));
            }
        }
    }

    fn start(&mut self, channels: usize, data: &[u8]) -> History {
        let mut h = DefaultHasher::new();
        (channels, data).hash(&mut h);
        let first = h.finish() as usize % SLOTS;
        let mut empty = None;
        let mut victim = None;
        for distance in 0..PROBES {
            let i = (first + distance) % SLOTS;
            match &self.0[i] {
                Slot::Ready(clip)
                    if clip.channels == channels
                        && !clip.packets.is_empty()
                        && clip.packets[0].data.as_ref() == data =>
                {
                    return History::Playing(clip.clone(), 0);
                }
                Slot::Ready(clip) if victim.is_none() && Rc::strong_count(clip) == 1 => {
                    victim = Some(i);
                }
                Slot::Empty if empty.is_none() => empty = Some(i),
                _ => {}
            }
        }
        let Some(i) = empty.or(victim) else {
            return History::Live;
        };
        self.0[i] = Slot::Recording(Clip {
            channels,
            packets: Vec::with_capacity(PACKETS),
        });
        History::Recording(i)
    }

    pub(super) fn decode(
        &mut self,
        history: &mut History,
        decoder: &mut Decoder,
        data: &[u8],
        max_frames: usize,
        out: &mut [f32],
    ) -> Result<usize, String> {
        let channels = decoder.channels();
        let eligible = data.len() <= 1276 && !data.is_empty();
        if matches!(history, History::Start) {
            *history = if eligible {
                self.start(channels, data)
            } else {
                History::Live
            };
        }
        if let History::Playing(clip, pos) = history {
            if let Some(p) = clip.packets.get(*pos)
                && p.frames <= max_frames
                && p.data.as_ref() == data
            {
                out[..p.pcm.len()].copy_from_slice(&p.pcm);
                *pos += 1;
                return Ok(p.frames);
            }
            let clip = clip.clone();
            let count = *pos;
            *history = History::Live;
            restore(decoder, &clip.packets[..count])?;
        }
        let result = decoder.decode(data, max_frames, out);
        if let History::Recording(i) = *history {
            if let Ok(decoded) = result
                && eligible
                && decoded <= MAX_CACHED_FRAMES
                && let Slot::Recording(clip) = &mut self.0[i]
                && clip.packets.len() < PACKETS
            {
                clip.packets.push(Packet {
                    data: data.into(),
                    pcm: out[..decoded * channels].into(),
                    frames: decoded,
                });
            } else {
                self.0[i] = Slot::Empty;
                *history = History::Live;
            }
        }
        result
    }
}

#[inline(never)]
fn restore(decoder: &mut Decoder, packets: &[Packet]) -> Result<(), String> {
    let mut scratch = [0.0f32; MAX_CACHED_FRAMES * 2];
    for packet in packets {
        decoder.decode(&packet.data, MAX_CACHED_FRAMES, &mut scratch[..packet.pcm.len()])?;
    }
    Ok(())
}
