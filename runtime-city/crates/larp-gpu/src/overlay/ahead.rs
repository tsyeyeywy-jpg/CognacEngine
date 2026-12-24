//! Painted pictures (the F10 menu, a painted corner panel) made ready away from the presenting thread.
//!
//! A picture of the menu takes 30 to 40 ms for an output of 2560 x 1440: the painting, the fitting to the window's shape
//! and the 13 MB written for the card. The present that was first to show it did all of that, so every change of the menu
//! made one frame that much longer. A thread of its own does it now, and the present goes on showing the picture before
//! until the new one is there.

use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

use super::Painter;

/// Width, height, format and squeeze of the output a picture is made for.
pub(super) type Output = (u32, u32, i32, (u32, u32));

/// What came of a job.
pub(super) enum Came<D> {
    Made(D),
    /// The painter has none for this output: not asked again for this number.
    Nothing,
    /// No memory for it: the next present asks again.
    Failed,
}

struct Job {
    number: u64,
    output: Output,
    painter: Painter,
    round: u64,
}

/// A place's picture asked for, being made and ready.
struct Desk<D> {
    asked: Option<(u64, Output)>,
    job: Option<Job>,
    done: Option<(u64, Output, Option<D>)>,
    /// One more each time the place is hidden: what was begun before that is of no use.
    round: u64,
}

impl<D> Desk<D> {
    const fn new() -> Self {
        Self { asked: None, job: None, done: None, round: 0 }
    }

    /// Asks for picture `number`; false if it is asked for already. One not begun yet gives way to it.
    fn ask(&mut self, number: u64, output: Output, painter: &Painter) -> bool {
        if self.asked == Some((number, output)) {
            return false;
        }
        self.asked = Some((number, output));
        self.job = Some(Job { number, output, painter: painter.clone(), round: self.round });
        true
    }

    fn finish(&mut self, job: &Job, came: Came<D>) {
        if job.round != self.round {
            return;
        }
        let made = match came {
            Came::Made(made) => Some(made),
            Came::Nothing => None,
            Came::Failed => {
                if self.asked == Some((job.number, job.output)) {
                    self.asked = None;
                }
                return;
            }
        };
        self.done = Some((job.number, job.output, made));
    }

    /// The picture made since `shown`, for this output.
    fn collect(&mut self, shown: u64, output: Output) -> Option<(u64, Option<D>)> {
        let (number, of, made) = self.done.take()?;
        (number > shown && of == output).then_some((number, made))
    }

    fn clear(&mut self) {
        *self = Self { round: self.round + 1, ..Self::new() };
    }
}

type Picture = super::copy::Buffer;

static DESKS: Mutex<[Desk<Picture>; 3]> = Mutex::new([const { Desk::new() }; 3]);
static CALL: Condvar = Condvar::new();

fn desks() -> MutexGuard<'static, [Desk<Picture>; 3]> {
    DESKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// For the present: the picture of `place` made since the one numbered `shown`, if there is one.
pub(super) fn collect(place: usize, shown: u64, output: Output) -> Option<(u64, Option<Picture>)> {
    desks()[place].collect(shown, output)
}

/// Has picture `number` of `place` made. Returns at once, except where no thread could be started: then it is made here.
pub(super) fn ask(place: usize, number: u64, output: Output, painter: &Painter) {
    let mut desks = desks();
    if !desks[place].ask(number, output, painter) {
        return;
    }
    if started() {
        drop(desks);
        CALL.notify_one();
        return;
    }
    let job = desks[place].job.take();
    drop(desks);
    if let Some(job) = job {
        make(place, &job);
    }
}

/// The place shows nothing any more.
pub(super) fn clear(place: usize) {
    desks()[place].clear();
}

fn started() -> bool {
    static THREAD: OnceLock<bool> = OnceLock::new();
    *THREAD.get_or_init(|| {
        std::thread::Builder::new()
            .name("cognac-menu-painter".into())
            .spawn(work)
            .inspect_err(|error| tracing::warn!(%error, "overlay: no thread for the menu's painting, the present paints it"))
            .is_ok()
    })
}

fn work() {
    loop {
        let (place, job) = {
            let mut desks = desks();
            loop {
                if let Some(next) = desks.iter_mut().enumerate().find_map(|(place, d)| Some((place, d.job.take()?))) {
                    break next;
                }
                desks = CALL.wait(desks).unwrap_or_else(|e| e.into_inner());
            }
        };
        make(place, &job);
    }
}

fn make(place: usize, job: &Job) {
    let came = super::copy::painted(&job.painter, job.output);
    desks()[place].finish(job, came);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    const OUT: Output = (2560, 1440, 28, (4096, 4096));

    fn painter() -> Painter {
        Arc::new(|_, _| None)
    }

    fn begun(desk: &mut Desk<&'static str>, number: u64) -> Job {
        desk.ask(number, OUT, &painter());
        desk.job.take().expect("a job")
    }

    #[test]
    fn a_picture_is_asked_for_once_and_the_newest_goes_first() {
        let mut desk = Desk::<&str>::new();
        assert!(desk.ask(1, OUT, &painter()));
        assert!(!desk.ask(1, OUT, &painter()), "every present asks: one job");
        assert!(desk.ask(2, OUT, &painter()));
        assert_eq!(desk.job.take().map(|j| j.number), Some(2), "1 was not begun and gives way");
        assert!(desk.ask(2, (1920, 1080, 28, (4096, 4096)), &painter()), "another output, another picture");
    }

    #[test]
    fn a_picture_older_than_the_newest_asked_is_still_shown_meanwhile() {
        let mut desk = Desk::new();
        let one = begun(&mut desk, 1);
        desk.ask(2, OUT, &painter());
        desk.finish(&one, Came::Made("one"));
        assert_eq!(desk.collect(0, OUT), Some((1, Some("one"))));
        assert_eq!(desk.collect(1, OUT), None, "taken once");
        let two = desk.job.take().expect("still to be made");
        desk.finish(&two, Came::Made("two"));
        assert_eq!(desk.collect(2, OUT), None, "not one that shows already");
    }

    #[test]
    fn a_picture_of_another_output_or_of_before_the_hiding_is_dropped() {
        let mut desk = Desk::new();
        let one = begun(&mut desk, 1);
        desk.finish(&one, Came::Made("one"));
        assert_eq!(desk.collect(0, (1920, 1080, 28, (4096, 4096))), None);
        let two = begun(&mut desk, 2);
        desk.clear();
        desk.finish(&two, Came::Made("two"));
        assert_eq!(desk.collect(0, OUT), None);
        assert!(desk.ask(2, OUT, &painter()), "shown again, asked again");
    }

    #[test]
    fn a_failure_is_tried_again_and_a_painter_with_nothing_is_not() {
        let mut desk = Desk::<&str>::new();
        let one = begun(&mut desk, 1);
        desk.finish(&one, Came::Failed);
        assert_eq!(desk.collect(0, OUT), None);
        assert!(desk.ask(1, OUT, &painter()));
        let one = desk.job.take().expect("a job");
        desk.finish(&one, Came::Nothing);
        assert_eq!(desk.collect(0, OUT), Some((1, None)));
        assert!(!desk.ask(1, OUT, &painter()));
    }

    /// The present's side of a picture that takes long: it is back at once, and the picture comes later.
    #[test]
    fn the_present_does_not_wait_for_the_painting() {
        let (began, go) = (Arc::new(std::sync::Barrier::new(2)), Arc::new(std::sync::Barrier::new(2)));
        let slow: Painter = {
            let (began, go) = (began.clone(), go.clone());
            Arc::new(move |_, _| {
                began.wait();
                go.wait();
                None
            })
        };
        let place = 2;
        ask(place, u64::MAX - 1, OUT, &slow);
        // Here only because `ask` came back with the painter still at work.
        began.wait();
        assert!(collect(place, 0, OUT).is_none());
        go.wait();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            if let Some((number, made)) = collect(place, 0, OUT) {
                assert_eq!((number, made.is_none()), (u64::MAX - 1, true));
                break;
            }
            assert!(std::time::Instant::now() < until, "never finished");
            std::thread::yield_now();
        }
        clear(place);
    }
}
