//! A gray texel in place of a null view, for a placed texture that is on its
//! way (the option `gray_textures`, off by default).
//!
//! The slot of a record of `crate::texevents`' registry reads zeros until
//! the texture's copy runs before every list that can read it
//! (`crate::texevents::hold`), while a mip handle has no level yet, and after
//! a released texture's linger. Zeros are black, and in a normal map of two
//! channels a normal that lies sideways.
//!
//! Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! crates/larp-gpu/src/descriptor/host.rs (`neutral_texture`, `neutral_for`;
//! its changelog 0.3.0, larpcity/larp #1818). Other than there:
//! - only the registry's textures, and of them only those of normalized
//!   formats: 0.5 is no neutral number, light or signed normal. The title's
//!   own null view (no address) stays null.
//! - The alpha reads 0, as a null view's: a surface cut out or blended by it
//!   stays away as it does now, and is no gray card for those frames.
//! - A view of an sRGB format reads the texel as sRGB.
//! - Slots held for a copy show it too, and the entries of lists.
//!
//! The plan: an A/B of the same drive with the option off and on. On by
//! default if surfaces no longer flash black where textures come in and
//! nothing gray stands out, else this file and its row go.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use windows::core::Interface;

use super::*;

/// Whether the option is on.
static ON: AtomicBool = AtomicBool::new(false);
/// Gray views written since the start: title slots and lists' entries.
static SHOWN: AtomicU64 = AtomicU64::new(0);

/// The bits of a gray view's kind beside [`NULL_KIND_GRAY`].
const ARRAY: u8 = 1;
const SRGB: u8 = 2;

/// Turns the option on or off. Slots made from then on go by it: one shown
/// gray stays so until it is made again.
pub fn ask(on: bool) {
    if ON.swap(on, Relaxed) != on {
        if on {
            tracing::info!("gray textures: a placed texture on its way reads gray instead of black");
        } else {
            tracing::info!("gray textures: a placed texture on its way reads black");
        }
    }
}

/// How the option stands, for the menu.
pub fn status() -> String {
    if asked() { format!("{} views shown gray so far", SHOWN.load(Relaxed)) } else { String::new() }
}

/// Whether the option is on.
pub(super) fn asked() -> bool {
    ON.load(Relaxed)
}

/// The kind of gray view that stands for `view` ([`HostHeap`]'s `null_kind`);
/// `None` where a null view has to.
fn kind(view: &View) -> Option<u8> {
    let View::Placed(false, resource, desc) = view else { return None };
    if (desc[10], desc[11]) == (0, 0) {
        return None;
    }
    let array = match D3D12_SRV_DIMENSION(desc[1] as i32) {
        D3D12_SRV_DIMENSION_TEXTURE2D => 0,
        D3D12_SRV_DIMENSION_TEXTURE2DARRAY => ARRAY,
        _ => return None,
    };
    // The view's format, or the description's if it names none.
    match crate::resource::pc_format(if desc[0] != 0 { desc[0] } else { resource[8] }) {
        // sRGB: RGBA8, BC1 to BC3, BGRA8 and BGRX8, BC7.
        29 | 72 | 75 | 78 | 91 | 93 | 99 => Some(NULL_KIND_GRAY | array | SRGB),
        // UNORM: RGBA16, RGB10A2, RGBA8, RG16, RG8, R16, R8, BC1 to BC5,
        // the 16-bit colours, BGRA8 and BGRX8, BC7.
        11 | 24 | 28 | 35 | 49 | 56 | 61 | 71 | 74 | 77 | 80 | 83 | 85..=88 | 98 | 115 => Some(NULL_KIND_GRAY | array),
        _ => None,
    }
}

/// The view of the texel of `kind`: one level, one slice.
fn view_desc(kind: u8) -> Option<D3D12_SHADER_RESOURCE_VIEW_DESC> {
    // Red, green and blue as they are, the alpha 0
    // (`D3D12_ENCODE_SHADER_4_COMPONENT_MAPPING`).
    const MAPPING: u32 = 1 << 3 | 2 << 6 | 4 << 9 | 1 << 12;
    let dimension = if kind & ARRAY != 0 { D3D12_SRV_DIMENSION_TEXTURE2DARRAY } else { D3D12_SRV_DIMENSION_TEXTURE2D };
    let mut words = [0; 10];
    words[1] = dimension.0 as u32;
    let mut desc = null_like_desc(&words)?;
    desc.Format = if kind & SRGB != 0 { DXGI_FORMAT_R8G8B8A8_UNORM_SRGB } else { DXGI_FORMAT_R8G8B8A8_UNORM };
    desc.Shader4ComponentMapping = MAPPING;
    Some(desc)
}

/// Writes the gray view of `kind` at `at`. False if there is no texel.
fn write(kind: u8, at: D3D12_CPU_DESCRIPTOR_HANDLE) -> bool {
    let (Some(host), Some(texture), Some(desc)) = (host(), texel(), view_desc(kind)) else { return false };
    // SAFETY: a live texture and a slot of our heap.
    unsafe { host.device.CreateShaderResourceView(texture, Some(&desc), at) };
    crate::shows::wrote(at, Some(texture), "as the gray texel");
    let views = SHOWN.fetch_add(1, Relaxed) + 1;
    if views.is_power_of_two() {
        tracing::info!(views, "gray textures: views shown gray while their texture was on its way (said at powers of two)");
    }
    true
}

/// Writes the gray view that stands for `view` at `at`, an entry of a
/// list's, if the option asks for it. False: a null view has to.
pub(super) fn show(view: &View, at: D3D12_CPU_DESCRIPTOR_HANDLE) -> bool {
    asked() && kind(view).is_some_and(|kind| crate::texevents::takes(view) && write(kind, at))
}

impl HostHeap {
    /// Shows the gray texel at title slot `index`, which shows nothing, for
    /// the registry's texture `view` names, if the option asks for it.
    /// False: the slot is as it was. Called under the slot's making lock.
    ///
    /// The slot counts as made from another record then ([`REMADE_AWAY`]):
    /// whatever its record names next makes it, and no view makes it null.
    pub(super) fn show_gray(&self, index: u32, view: &View) -> bool {
        if !asked() || self.sampler {
            return false;
        }
        let Some(kind) = kind(view) else { return false };
        let (Some(shows), Some(made)) = (self.null_kind.get(index as usize), self.made.get(index as usize)) else {
            return false;
        };
        if shows.load(Relaxed) != kind {
            if !write(kind, self.cpu(index)) {
                return false;
            }
            shows.store(kind, Relaxed);
            self.set_shift(index, 0);
        }
        made.store(REMADE_AWAY, Relaxed);
        true
    }
}

/// The gray texel, made at its first use and kept for the run: no slot has
/// to hold it.
fn texel() -> Option<&'static ID3D12Resource> {
    static TEXEL: OnceLock<Option<ID3D12Resource>> = OnceLock::new();
    TEXEL
        .get_or_init(|| {
            let made = host().and_then(make_texel);
            if made.is_none() {
                tracing::warn!("gray textures: the host made no texel, textures on their way read black");
            }
            made
        })
        .as_ref()
}

fn make_texel(host: &crate::host::Host) -> Option<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: 1,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_R8G8B8A8_TYPELESS,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    };
    let mut texture: Option<ID3D12Resource> = None;
    // SAFETY: plain creation.
    unsafe {
        host.device
            .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut texture)
            .ok()?;
    }
    let texture = texture?;
    crate::hostmem::committed(crate::hostmem::Pool::Bind, &heap, &texture);
    let (upload, data) = host.upload_buffer(crate::hostmem::Pool::Upload, 256)?;
    // SAFETY: the mapping holds 256 bytes; the locations name live resources
    // (borrowed, not counted), which stay until the copy has run.
    unsafe {
        data.write_bytes(0x80, 4);
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&texture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&upload),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: DXGI_FORMAT_R8G8B8A8_TYPELESS,
                        Width: 1,
                        Height: 1,
                        Depth: 1,
                        RowPitch: 256,
                    },
                },
            },
        };
        run_copy(&host.device, |list| list.CopyTextureRegion(&to, 0, 0, 0, &from, None))?;
    }
    Some(texture)
}

/// Runs what `record` records on a copy queue of its own, to its end.
fn run_copy(device: &ID3D12Device, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> Option<()> {
    let queue = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() };
    // SAFETY: plain creation; every object lives until the fence has signalled.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&queue).ok()?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY).ok()?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &allocator, None).ok()?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?;
        record(&list);
        list.Close().ok()?;
        queue.ExecuteCommandLists(&[Some(list.cast().ok()?)]);
        queue.Signal(&fence, 1).ok()?;
        // (With no event the call itself waits.)
        fence.SetEventOnCompletion(1, windows::Win32::Foundation::HANDLE::default()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RGBA8, 64x64, seven levels, standard order: 64 KiB of memory.
    const KEY: [u32; 14] = [3, 0, 0, 0, 64, 0, 64, 0x7_0001, 28, 1, 0, 0x109, 0, 0];
    const BYTES: usize = 64 << 10;

    /// The view words of every level at `address`.
    fn words(format: u32, dimension: u32, address: u64) -> [u32; 16] {
        let mut words = [0; 16];
        (words[0], words[1], words[2], words[5]) = (format, dimension, 0x1688, u32::MAX);
        (words[10], words[11]) = (address as u32, (address >> 32) as u32);
        words
    }

    fn view(format: u32, dimension: u32) -> View {
        View::Placed(false, KEY, words(format, dimension, 0x1_0000_0000))
    }

    #[test]
    fn only_shades_in_flat_textures_have_a_gray_texel() {
        // 2D and 2D array; linear, sRGB and the description's own format.
        assert_eq!(kind(&view(98, 4)), Some(NULL_KIND_GRAY));
        assert_eq!(kind(&view(99, 4)), Some(NULL_KIND_GRAY | SRGB));
        assert_eq!(kind(&view(83, 5)), Some(NULL_KIND_GRAY | ARRAY));
        assert_eq!(kind(&view(0, 4)), Some(NULL_KIND_GRAY));
        // Numbers, light, signed normals, depth, alpha alone.
        for format in [30, 42, 57, 62, 95, 96, 2, 10, 26, 41, 84, 51, 31, 81, 45, 46, 65] {
            assert_eq!(kind(&view(format, 4)), None, "format {format}");
        }
        // Buffers, 1D, multisampled, 3D, cubes, structures.
        for dimension in [0, 1, 2, 3, 6, 7, 8, 9, 10, 11] {
            assert_eq!(kind(&view(98, dimension)), None, "dimension {dimension}");
        }
    }

    #[test]
    fn a_view_of_no_memory_and_other_views_stay_null() {
        assert_eq!(kind(&View::Placed(false, KEY, words(98, 4, 0))), None);
        assert_eq!(kind(&View::Placed(true, KEY, words(98, 4, 0x1_0000_0000))), None);
        assert_eq!(kind(&View::Shader(0, Some([98, 4, 0, 0, 0, 1, 0, 0, 0, 0]))), None);
        assert_eq!(kind(&View::Constant(0, 256)), None);
        assert_eq!(kind(&View::Sampler([0; 13])), None);
    }

    #[test]
    fn a_gray_kind_is_no_null_kind_and_its_view_reads_no_alpha() {
        let nulls = [
            NULL_KIND_OTHER,
            NULL_KIND_CBV,
            NULL_KIND_BUF_SRV,
            NULL_KIND_BUF_UAV,
            NULL_KIND_DEFAULT_SRV,
            NULL_KIND_BUF_UAV_RAW,
            NULL_KIND_BUF_UAV_FLOAT,
        ];
        for bits in 0..=(ARRAY | SRGB) {
            assert!(!nulls.contains(&(NULL_KIND_GRAY | bits)));
            let desc = view_desc(NULL_KIND_GRAY | bits).unwrap();
            let format = if bits & SRGB != 0 { DXGI_FORMAT_R8G8B8A8_UNORM_SRGB } else { DXGI_FORMAT_R8G8B8A8_UNORM };
            assert_eq!(desc.Format, format);
            // Each channel's source, three bits each: 0 to 3 a channel, 4 zero.
            let from: Vec<u32> = (0..4).map(|c| desc.Shader4ComponentMapping >> (3 * c) & 7).collect();
            assert_eq!(from, [0, 1, 2, 4]);
            // SAFETY: the union member the dimension names.
            unsafe {
                if bits & ARRAY != 0 {
                    assert_eq!(desc.ViewDimension, D3D12_SRV_DIMENSION_TEXTURE2DARRAY);
                    let array = desc.Anonymous.Texture2DArray;
                    assert_eq!((array.MipLevels, array.FirstArraySlice, array.ArraySize), (1, 0, 1));
                } else {
                    assert_eq!(desc.ViewDimension, D3D12_SRV_DIMENSION_TEXTURE2D);
                    assert_eq!(desc.Anonymous.Texture2D.MipLevels, 1);
                }
            }
        }
    }

    #[test]
    #[ignore = "requires a D3D12 device"]
    fn the_texel_holds_the_middle_of_each_channel() {
        let host = host().expect("a D3D12 device");
        let texel = texel().expect("the texel");
        let mut read = None;
        run_copy(&host.device, |list| read = crate::capture::read_back(&host.device, list, texel)).expect("a copy");
        let (buffer, footprint) = read.expect("a readback buffer");
        let mut data = std::ptr::null_mut();
        // SAFETY: the copy has run; the buffer holds the texel's row.
        let bytes = unsafe {
            buffer.Map(0, None, Some(&mut data)).expect("mapped");
            std::slice::from_raw_parts(data.cast::<u8>().add(footprint.Offset as usize), 4).to_vec()
        };
        assert_eq!(bytes, [0x80; 4]);
    }

    /// Title memory for one such texture (kept for the process).
    fn memory() -> u64 {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        // SAFETY: a plain allocation.
        let at = unsafe { VirtualAlloc(std::ptr::null(), BYTES, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
        assert!(!at.is_null());
        at as u64
    }

    /// A submission of no lists, and the title's wait for its next frame.
    fn frames(n: u32) {
        for _ in 0..n {
            host().expect("a D3D12 device").execute(&[]);
            crate::frame::wait(std::ptr::null_mut(), 0, 1000, std::ptr::null(), 0, std::ptr::null_mut());
        }
    }

    #[test]
    #[ignore = "requires a D3D12 device; run alone (the registry is the process's)"]
    fn a_slot_is_gray_only_while_it_has_no_texture_and_only_if_asked() {
        use crate::descriptor as d;
        let mut made: crate::object::This = std::ptr::null_mut();
        // (No placement behind the plain description.)
        let desc = [
            d::HeapDesc { kind: d::VIEWS_KIND, count: 64, flags: d::SHADER_VISIBLE, nodes: 0 },
            d::HeapDesc { kind: 0, count: 0, flags: 0, nodes: 0 },
        ];
        assert_eq!(d::create_heap(std::ptr::null_mut(), desc.as_ptr(), &d::HEAP_IIDS[0], &mut made), 0);
        let heap = d::heap(made);
        let shown = heap.host().expect("its host heap");
        let before = SHOWN.load(Relaxed);
        for (index, asked) in [(0, false), (1, true), (2, false)] {
            ask(asked);
            let (address, handle) = (memory(), heap.handle(index).unwrap());
            let place = || d::create_placed_srv(std::ptr::null_mut(), &KEY, &words(28, 4, address), handle);
            let shows = || (shown.keeps(index), shown.null_kind[index as usize].load(Relaxed) == NULL_KIND_GRAY);
            place();
            // Draws bind it before its copy is sent: it is held on nothing.
            for _ in 0..2 {
                shown.mirror(index, handle, true);
                assert_eq!(shows(), (false, asked), "on its way, asked {asked}");
            }
            frames(2);
            assert_eq!(shows(), (true, false), "its texture, asked {asked}");
            crate::texevents::released(address as usize, BYTES);
            frames(6);
            assert_eq!(shows(), (false, asked), "released, asked {asked}");
            // A list's own slot for the same record.
            let released = d::view(handle).expect("its view");
            assert_eq!(show(&released, shown.cpu(40)), asked);
            // The same view again: its texture takes the gray's place.
            place();
            frames(2);
            assert_eq!(shows(), (true, false), "placed again, asked {asked}");
            crate::texevents::released(address as usize, BYTES);
            frames(6);
            assert_eq!(shows(), (false, asked), "released again, asked {asked}");
            // The record names no view: the null view of every such slot.
            // SAFETY: the first word of a record in a heap of this test.
            unsafe { (handle as *mut u32).write_volatile(0) };
            shown.mirror(index, handle, false);
            assert_eq!(shows(), (false, false), "no view, asked {asked}");
        }
        // Written once each of the three times the slot had no texture, however
        // often it was bound, and once for the list's slot.
        assert_eq!(SHOWN.load(Relaxed) - before, 4);
    }
}
