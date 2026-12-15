//! The whole way of a streamed texture on a device, the real driver's: the
//! title's bytes land in the read buffers on threads of their own, their
//! levels are detiled there, the drain (`Host::mips_send`) puts them on the
//! card, and each level read back from there is compared with the plain image
//! of the title's bytes, detiled in one go.

use super::*;

/// 1024x1024 RGBA8 in eleven levels and two slices, SW_64KB_S: the finer
/// levels in blocks of their own, the coarsest together in one.
const KEY: [u32; 14] = [3, 0, 0, 0, 1024, 0, 1024, 0xB_0002, 28, 1, 0, 0x109, 0, 0];

/// A texture as the title has it in its files.
struct Title {
    content: Content,
    /// Its console image, every level of it.
    bytes: Vec<u8>,
}

impl Title {
    fn new(index: u32) -> Title {
        let shape = crate::texevents::handle_shape(&KEY, 0).expect("a layout");
        let size = shape.layout().size as usize;
        let mut state = 0x9E37_79B9_7F4A_7C15_u64 ^ u64::from(index);
        let mut bytes = Vec::with_capacity(size + 8);
        while bytes.len() < size {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            bytes.extend_from_slice(&state.to_le_bytes());
        }
        bytes.truncate(size);
        Title { content: Content { path: 0x7E57, index }, bytes }
    }

    /// A handle for its levels from `first` on, to be read.
    fn handle(&self, first: u32) -> u64 {
        let handle = hand_out(&Range {
            kind: Kind::InPlace,
            texinfo: 0,
            class: 0,
            desc: KEY,
            first,
            size: self.bytes.len() as u64,
            cpu_read: false,
            shifted: false,
            content: Some(self.content),
        });
        self.opened(handle);
        handle
    }

    /// The texture of the handle's open change, if it is not the store's:
    /// one that rests in a state a copy reads too, for
    /// [`Title::is_on_the_card`], and else as any other.
    fn opened(&self, handle: u64) -> Option<Arc<Hosted>> {
        with_mips(|m| {
            let c = record(m, handle).expect("the record").changes.back_mut().expect("an open change");
            if !c.found {
                c.hosted = Hosted::for_loaded(c.shape.as_ref().expect("a layout"));
                return c.hosted.clone();
            }
            None
        })
    }

    /// The reads of the handle's open change, one a slice for all the levels
    /// it brings, each landing in two halves on two threads.
    fn read(&self, handle: u64) {
        let (new, shape) = with_mips(|m| {
            let c = record(m, handle).expect("the record").changes.back().expect("an open change");
            (c.new, c.shape.clone().expect("a layout"))
        });
        let layout = shape.layout();
        let mut requests = Vec::new();
        for slice in (0..layout.slices).filter(|_| new.0 < new.1) {
            let places: Vec<(u64, u64)> = (new.0..new.1).map(|level| place(layout, level, slice)).collect();
            let from = places.iter().map(|p| p.0).min().expect("a level") as usize;
            let len = places.iter().map(|p| p.1).max().expect("a level") as usize - from;
            let at = read_into(handle, from as u64, len as u64) as usize;
            for (start, len) in [(0, len / 2), (len / 2, len - len / 2)] {
                requests.push((from + start, destination(at + start, len)));
            }
        }
        issued(handle);
        std::thread::scope(|s| {
            for (from, into) in requests {
                s.spawn(move || {
                    let Destination::Buffer(hold) = &into else { panic!("no read buffer for a read") };
                    let bytes = &self.bytes[from..from + hold.len];
                    // SAFETY: this request's bytes of a buffer it holds.
                    unsafe { hold.memory.at.add(hold.from).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
                    landed(into, true);
                });
            }
        });
    }

    /// The handle goes to its levels from `first` on: whether into a new
    /// texture. Else the store has one, which nothing is read for.
    fn goes_to(&self, handle: u64, first: u32) -> bool {
        set_levels(handle, first);
        let new = self.opened(handle).is_some();
        assert_eq!(new, wants_reads(handle));
        if new {
            self.read(handle);
        } else {
            issued(handle);
        }
        new
    }

    /// The handle's slots show a texture of the levels from `first` on, and
    /// each of them on the card is the title's.
    fn is_on_the_card(&self, handle: u64, first: u32) {
        let shown = with_mips(|m| record(m, handle).expect("the record").shown.clone());
        let (held, shape, hosted) = shown.expect("a texture shown");
        assert_eq!(held, first);
        assert!(hosted.ready() && !hosted.lacks());
        let (entry, waiting) = crate::texevents::entry_for_test(handle).expect("an entry");
        assert!(Arc::ptr_eq(&entry, &hosted) && waiting == 0);
        let host = crate::host::host().expect("the device");
        let layout = shape.layout();
        for level in first..layout.desc.mips {
            let plan = plan(&shape, &hosted, level).expect("a level it holds");
            let read = host.read_now(hosted.made().expect("a texture"), &plan.parts, plan.total).expect("read back");
            // SAFETY: the bytes read back hold each footprint.
            let card = unsafe { tight(read.as_ptr(), &plan.parts, plan.rows, plan.row_bytes) };
            let pitch = plan.row_bytes as usize;
            let mut titles = vec![0u8; pitch * plan.rows as usize * layout.slices as usize];
            for (slice, image) in titles.chunks_exact_mut(pitch * plan.rows as usize).enumerate() {
                let len = image.len();
                layout.detile(&self.bytes, level, slice as u32, image, pitch, len).expect("a plain image");
            }
            assert!(card == titles, "level {level} on the card is not the title's");
        }
    }
}

/// With the textures made by the drain and by the workers: a hand-out, a
/// growth that keeps levels, one the host has no memory for, and the ways
/// back to two textures kept on the card, which read and copy nothing.
#[test]
#[ignore = "requires an isolated D3D12 adapter test process"]
fn what_a_handle_shows_on_the_card_is_the_titles_image() {
    let host = crate::host::host().expect("D3D12");
    let mut number = 0;
    let mut drain = || {
        number += 1;
        host.mips_send(number);
    };
    for off_thread in [false, true] {
        set_off_thread(Some(off_thread));
        let title = Title::new(u32::from(off_thread));
        let handle = title.handle(3);
        title.read(handle);
        drain();
        title.is_on_the_card(handle, 3);
        assert!(title.goes_to(handle, 1));
        drain();
        title.is_on_the_card(handle, 1);

        set_levels(handle, 0);
        let finest = title.opened(handle).expect("read");
        if off_thread {
            finest.refuse_for_test();
        }
        title.read(handle);
        if !off_thread {
            // (The change is complete, and the drain the first to ask.)
            let shown = with_mips(|m| record(m, handle).expect("the record").shown.clone()).expect("a texture");
            assert!(Arc::ptr_eq(&shown.2, &finest) && finest.made().is_none());
            finest.refuse_for_test();
        }
        drain();
        title.is_on_the_card(handle, 1);

        assert!(!title.goes_to(handle, 3), "kept on the card since the growth");
        drain();
        title.is_on_the_card(handle, 3);
        assert!(!title.goes_to(handle, 1));
        drain();
        title.is_on_the_card(handle, 1);
        // A drop the store has nothing for: copied on the card alone.
        assert!(title.goes_to(handle, 5));
        drain();
        title.is_on_the_card(handle, 5);
        release(handle);
    }
    set_off_thread(None);
    let wrong: Vec<u64> = WRONG.iter().map(|n| n.load(Relaxed)).collect();
    let mut expected = [0; PREMISES];
    expected[REFUSED] = 2;
    assert_eq!(wrong, expected);
}
