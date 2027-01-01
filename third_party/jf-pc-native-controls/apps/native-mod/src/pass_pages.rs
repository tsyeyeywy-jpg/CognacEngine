//! The game's memory as one pass over its mappings reads it (`native_input::bind_keyboard`), a page at a time.
//!
//! The pass goes over every mapping of the control system each ten input updates and reads three to five small pieces of each, some of it several
//! times over. With a call into Windows for every piece (`ReadProcessMemory`, which only fails where memory is gone) that was some thousands of
//! calls on the game's own thread, under the lock of its control system: every tenth frame was 4 ms longer than the others, a hitch three times a
//! second. The mappings lie close together, so now each page is asked for once in a pass, by the same call, and the pieces are taken out of it.
//!
//! A page is what it was when it was read. The game's lock keeps the mappings as they are for the pass, and whatever the pass itself changes
//! ends with [`forget`]. `LARP_NATIVE_INPUT_PAGES=0`: a call for every piece, as before.
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

const PAGE: usize = 0x1000;
/// Larger pieces (the table of the controls) are read by one call of their own.
const LARGEST: usize = 4 * PAGE;

#[derive(Default)]
struct Pages {
    on: bool,
    /// Where in `bytes` a page lies; `None`: it cannot be read.
    at: HashMap<u64, Option<usize>>,
    last: Option<(u64, usize)>,
    bytes: Vec<u8>,
}

thread_local! {
    static PAGES: RefCell<Pages> = RefCell::default();
}

/// While it lives, this thread's small reads go by pages.
pub(crate) struct Pass(());

impl Pass {
    pub(crate) fn begin() -> Self {
        static ON: OnceLock<bool> = OnceLock::new();
        let on = *ON.get_or_init(|| !std::env::var("LARP_NATIVE_INPUT_PAGES").is_ok_and(|v| v.trim() == "0"));
        PAGES.with_borrow_mut(|p| {
            p.forget();
            p.on = on;
        });
        Pass(())
    }

    /// How many pages it has read.
    pub(crate) fn pages(&self) -> usize {
        PAGES.with_borrow(|p| p.bytes.len() / PAGE)
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        PAGES.with_borrow_mut(|p| {
            p.forget();
            p.on = false;
        });
    }
}

/// Something of the game's was written: what was read before is not to be gone by.
pub(crate) fn forget() {
    PAGES.with_borrow_mut(Pages::forget);
}

impl Pages {
    fn forget(&mut self) {
        self.at.clear();
        self.last = None;
        self.bytes.clear();
    }

    fn page(&mut self, page: u64, read: &impl Fn(u64, &mut [u8]) -> bool) -> Option<usize> {
        if let Some((_, at)) = self.last.filter(|l| l.0 == page) {
            return Some(at);
        }
        let at = match self.at.get(&page) {
            Some(&at) => at?,
            None => {
                let at = self.bytes.len();
                self.bytes.resize(at + PAGE, 0);
                let there = read(page * PAGE as u64, &mut self.bytes[at..]);
                if !there {
                    self.bytes.truncate(at);
                }
                self.at.insert(page, there.then_some(at));
                there.then_some(at)?
            }
        };
        self.last = Some((page, at));
        Some(at)
    }

    fn copy(&mut self, at: u64, len: usize, read: &impl Fn(u64, &mut [u8]) -> bool) -> Option<Vec<u8>> {
        let mut piece = Vec::with_capacity(len);
        while piece.len() < len {
            let now = at + piece.len() as u64;
            let (page, from) = (now / PAGE as u64, (now % PAGE as u64) as usize);
            let some = (PAGE - from).min(len - piece.len());
            let there = self.page(page, read)?;
            piece.extend_from_slice(&self.bytes[there + from..][..some]);
        }
        Some(piece)
    }
}

/// The piece, if a pass is on for this thread and it is a small one (`None`: read it by itself). Inside, `None` is a piece that cannot be read.
pub(crate) fn copy(at: u64, len: usize, read: impl Fn(u64, &mut [u8]) -> bool) -> Option<Option<Vec<u8>>> {
    PAGES.with_borrow_mut(|p| (p.on && len <= LARGEST).then(|| p.copy(at, len, &read)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Memory from 0x10000 on, four pages of it, the third of which is gone.
    fn memory(at: u64, into: &mut [u8]) -> bool {
        let from = (at - 0x1_0000) as usize;
        if from / PAGE == 2 || from + into.len() > 4 * PAGE {
            return false;
        }
        for (i, b) in into.iter_mut().enumerate() {
            *b = ((from + i) * 7 + (from + i) / 256) as u8;
        }
        true
    }

    #[test]
    fn a_piece_is_the_same_as_by_itself() {
        assert!(copy(0x1_0000, 8, memory).is_none(), "no pass is on");
        let pass = Pass::begin();
        for (at, len) in [(0x1_0000, 1), (0x1_0ff0, 0x10), (0x1_0ffc, 8), (0x1_0123, 0x48), (0x1_0800, 0x1000), (0x1_1ff8, 8), (0x1_3000, 0x1000)] {
            let mut itself = vec![0; len];
            assert!(memory(at, &mut itself));
            assert_eq!(copy(at, len, memory), Some(Some(itself)), "{at:#x} {len:#x}");
        }
        for (at, len) in [(0x1_1ff8, 9), (0x1_2000, 4), (0x1_2ffc, 8), (0x1_3ffc, 8)] {
            assert_eq!(copy(at, len, memory), Some(None), "{at:#x} {len:#x}");
        }
        assert!(copy(0x1_0000, LARGEST + 1, memory).is_none());
        assert_eq!(pass.pages(), 3);
        drop(pass);
        assert!(copy(0x1_0000, 8, memory).is_none());
    }

    #[test]
    fn a_page_is_asked_for_once_until_something_is_written() {
        let (calls, value) = (Cell::new(0), Cell::new(1));
        let read = |_: u64, into: &mut [u8]| {
            calls.set(calls.get() + 1);
            into.fill(value.get());
            true
        };
        let _pass = Pass::begin();
        for i in 0..500 {
            assert_eq!(copy(0x5_0000 + i * 8, 8, read), Some(Some(vec![1; 8])));
        }
        assert_eq!(calls.get(), 1);
        value.set(2);
        assert_eq!(copy(0x5_0000, 1, read), Some(Some(vec![1])));
        forget();
        assert_eq!((copy(0x5_0000, 1, read), calls.get()), (Some(Some(vec![2])), 2));
    }
}
