//! The view slot of a placed texture when the title gives its memory back
//! and places the same view there again, by the title's own calls and whole
//! submissions (of no lists), on a device. The registry of
//! `crate::texevents`, its queue and the frame counter are the process's:
//! each of these runs alone.

use super::*;

/// RGBA8, 64x64, seven levels, standard order: 64 KiB of memory.
const KEY: [u32; 14] = [3, 0, 0, 0, 64, 0, 64, 0x7_0001, 28, 1, 0, 0x109, 0, 0];
const BYTES: usize = 64 << 10;

/// Title memory for one such texture (kept for the process).
fn memory() -> u64 {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
    // SAFETY: a plain allocation.
    let at = unsafe { VirtualAlloc(std::ptr::null(), BYTES, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
    assert!(!at.is_null());
    at as u64
}

/// The title's view of every level of the texture at `address`, written at
/// `handle`.
fn place(address: u64, handle: u64) {
    let mut words = [0u32; 16];
    (words[0], words[1], words[2], words[5]) = (28, 4, 0x1688, u32::MAX);
    (words[10], words[11]) = (address as u32, (address >> 32) as u32);
    create_placed_srv(std::ptr::null_mut(), &KEY, &words, handle);
}

/// A shader-visible view heap of the title's.
fn view_heap<'a>() -> &'a Heap {
    let mut made: This = std::ptr::null_mut();
    // (No placement behind the plain description.)
    let desc = [
        HeapDesc { kind: VIEWS_KIND, count: 64, flags: SHADER_VISIBLE, nodes: 0 },
        HeapDesc { kind: 0, count: 0, flags: 0, nodes: 0 },
    ];
    assert_eq!(create_heap(std::ptr::null_mut(), desc.as_ptr(), &HEAP_IIDS[0], &mut made), 0);
    heap(made)
}

/// A submission, and the title's wait for its next frame.
fn frame(host: &crate::host::Host) {
    host.execute(&[]);
    let before = crate::frame::current();
    crate::frame::wait(std::ptr::null_mut(), 0, 1000, std::ptr::null(), 0, std::ptr::null_mut());
    assert_eq!(crate::frame::current(), before + 1);
}

#[test]
#[ignore = "requires a D3D12 device; run alone (the registry is the process's)"]
fn a_view_placed_again_where_it_was_shows_its_texture() {
    let host = crate::host::host().expect("a D3D12 device");
    let heap = view_heap();
    let shown = heap.host().expect("its host heap");
    // The frames between the release and the next placement: none, some
    // while the slot still shows the released texture, and after it is null.
    let wrong: Vec<u32> = (0..6)
        .filter(|&frames| {
            let (address, handle) = (memory(), heap.handle(frames).unwrap());
            place(address, handle);
            frame(host);
            assert!(shown.keeps(frames), "the first placement's texture");
            crate::texevents::released(address as usize, BYTES);
            for _ in 0..frames {
                frame(host);
            }
            place(address, handle);
            for _ in 0..6 {
                frame(host);
            }
            !shown.keeps(frames)
        })
        .collect();
    assert_eq!(wrong, [0u32; 0], "frames from the release to the placement after which the slot reads null");
}

#[test]
#[ignore = "requires a D3D12 device; run alone (the registry is the process's)"]
fn a_view_placed_before_its_heap_is_bound_is_made_with_the_host_heap() {
    let host = crate::host::host().expect("a D3D12 device");
    let heap = view_heap();
    let handle = heap.handle(5).unwrap();
    place(memory(), handle);
    // The drain that would make the slot: the heap has no host heap yet.
    frame(host);
    assert!(heap.host.get().is_none());
    assert!(heap.host().expect("its host heap").keeps(5));
}

#[test]
#[ignore = "requires a D3D12 device; run alone (the registry is the process's)"]
fn a_drain_leaves_the_buffer_view_a_draw_made_in_a_textures_slot() {
    let host = crate::host::host().expect("a D3D12 device");
    let heap = view_heap();
    let shown = heap.host().expect("its host heap");
    let (index, handle) = (7, heap.handle(7).unwrap());
    // All of it before one submission: a texture's view, a raw view of a
    // buffer written over it, and the slot's making for the draws that pick
    // it by an index (`crate::draw`'s pass over such views).
    place(memory(), handle);
    let address = memory();
    let buffer = [1, 0, 0, 0, BYTES as u32, 0, 1, 0x1_0001, 0, 1, 0, 1, 0, 0];
    let mut words = [0u32; 16];
    (words[0], words[1], words[2]) = (39, 1, 0x1688);
    (words[6], words[8]) = (BYTES as u32 / 4, 1);
    (words[10], words[11]) = (address as u32, (address >> 32) as u32);
    create_placed_srv(std::ptr::null_mut(), &buffer, &words, handle);
    assert!(!shown.keeps(index), "a buffer view is made for a draw only");
    shown.mirror(index, handle, true);
    assert!(shown.keeps(index), "the buffer's host copy");
    // The drain makes the slots again that the texture's event wrote; the
    // lists behind it read this one.
    host.execute(&[]);
    assert!(shown.keeps(index), "null for the lists that read the buffer");
}
