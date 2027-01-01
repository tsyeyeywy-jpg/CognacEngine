//! Optional complete queue trace. A frame here ends at Clock::frame, not when a worker happens to poll a fence.
//! Lists of earlier frames can land after the frame line, and after lists on other queues.
//! Times are raw GPU ticks, including the window (W) and keep-awake (K) intervals when available.
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::sync::Mutex;

use super::LISTS;
use super::super::work::WINDOWS;

pub(super) struct Trace<W = BufWriter<File>> {
    file: Option<W>,
    frame: u64,
    closed: Box<[u64]>,
    windows: [u64; WINDOWS],
}

pub(super) fn open(rate: f64) -> Option<Mutex<Trace>> {
    let path = std::env::var_os("LARP_PC_QUEUE_TRACE").filter(|s| !s.is_empty() && s != "0")?;
    let file = File::create_new(&path)
        .inspect_err(|e| tracing::warn!("LARP_PC_QUEUE_TRACE: {path:?}: {e}"))
        .ok()?;
    Some(Mutex::new(Trace::new(BufWriter::with_capacity(256 << 10, file), rate)))
}

impl<W: Write> Trace<W> {
    fn new(file: W, rate: f64) -> Self {
        let mut trace = Trace { file: Some(file), frame: 1, closed: vec![0; LISTS].into_boxed_slice(), windows: [0; WINDOWS] };
        trace.write(|out| writeln!(out, "queues 1 {rate}"));
        trace
    }

    fn write(&mut self, emit: impl FnOnce(&mut W) -> io::Result<()>) {
        if let Some(out) = &mut self.file && let Err(e) = emit(out) {
            self.file = None;
            tracing::warn!("LARP_PC_QUEUE_TRACE: stopped writing: {e}");
        }
    }

    pub(super) fn name(&mut self, kind: u64, name: &str) {
        self.write(|out| writeln!(out, "N {kind:x} {}", name.replace(['\n', '\r'], " ")));
    }

    pub(super) fn close(&mut self, number: usize) {
        self.closed[number] = self.frame;
    }

    pub(super) fn landed(&mut self, queue: usize, number: usize, marks: &[u64], at: &[u64]) {
        let frame = self.closed[number];
        self.write(|out| {
            write!(out, "L {frame} {queue} {}", at[0])?;
            for (&kind, &end) in marks.iter().zip(&at[1..]) {
                write!(out, " {kind:x} {end}")?;
            }
            writeln!(out)
        });
    }

    pub(super) fn awake(&mut self, [from, to]: [u64; 2]) {
        self.write(|out| writeln!(out, "K {from} {to}"));
    }

    pub(super) fn window_ends(&mut self, slot: usize, shown: u64) {
        self.windows[slot] = shown;
    }

    pub(super) fn window(&mut self, slot: usize, [from, to]: [u64; 2]) {
        let shown = self.windows[slot];
        self.write(|out| writeln!(out, "W {shown} {slot} {from} {to}"));
    }

    /// A subinterval of W, tagged at list close like W even when the overlay clock is off.
    pub(super) fn neural(&mut self, slot: usize, dispatch: u8, [start, encoded, evaluated, resolved]: [u64; 4]) {
        let shown = self.windows[slot];
        self.write(|out| writeln!(out, "R {shown} {slot} {dispatch} {start} {encoded} {evaluated} {resolved}"));
    }

    pub(super) fn frame(&mut self, begun: u64, shown: u64) {
        let frame = self.frame;
        self.frame += 1;
        self.write(|out| {
            writeln!(out, "F {frame} {begun} {shown}")?;
            if frame.is_multiple_of(16) { out.flush()?; }
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_fences_and_reused_list_numbers_keep_the_original_frame() {
        let mut t = Trace::new(Vec::new(), 1000.0);
        t.name(31, "draw\none");
        t.close(17);
        t.frame(5, 2);
        t.close(19);
        t.landed(6, 19, &[31], &[30, 40]);
        t.frame(6, 3);
        t.landed(0, 17, &[10, 31], &[10, 12, 29]);
        t.close(17);
        t.landed(1, 17, &[31], &[39, 55]);
        t.window_ends(1, 4);
        t.frame(7, 4);
        t.window(1, [42, 46]);
        t.awake([47, 50]);
        let text = String::from_utf8(t.file.unwrap()).unwrap();
        assert_eq!(text, "queues 1 1000\nN 1f draw one\nF 1 5 2\nL 2 6 30 1f 40\nF 2 6 3\nL 1 0 10 a 12 1f 29\nL 3 1 39 1f 55\nF 3 7 4\nW 4 1 42 46\nK 47 50\n");
    }

    #[test]
    fn neural_stages_keep_the_window_frame_even_when_another_slot_lands_first() {
        let mut t = Trace::new(Vec::new(), 1000.0);
        t.window_ends(1, 14);
        t.frame(16, 14);
        t.window_ends(2, 15);
        t.neural(2, 1, [41, 42, 49, 51]);
        t.neural(1, 2, [21, 25, 36, 37]);
        t.window(1, [20, 38]);
        t.window_ends(1, 16);
        t.neural(1, 2, [56, 58, 67, 71]);
        let text = String::from_utf8(t.file.unwrap()).unwrap();
        assert_eq!(text, "queues 1 1000\nF 1 16 14\nR 15 2 1 41 42 49 51\nR 14 1 2 21 25 36 37\nW 14 1 20 38\nR 16 1 2 56 58 67 71\n");
    }

    #[test]
    fn a_full_disk_disables_only_the_trace() {
        let mut t = Trace::new(io::Cursor::new([0u8; 16]), 1000.0);
        assert!(t.file.is_some());
        t.frame(1, 0);
        assert!(t.file.is_none());
        t.close(30);
        t.landed(7, 30, &[3], &[0, 1]);
    }
}
