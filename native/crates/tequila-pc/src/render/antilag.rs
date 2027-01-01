//! AMD Anti-Lag 2. Optional D3D12 driver extension, no side-loaded runtime.
//! ABI from GPUOpen-LibrariesAndSDKs/AntiLag2-SDK (MIT, see antilag-LICENSE.txt).
use std::{ffi::c_void, ptr, sync::OnceLock};
use windows::core::{GUID, IUnknown, Interface};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

#[repr(C)]
struct State {
    size: u32,
    version: u32,
    mode: u32,
    control: *const u8,
    length: u32,
    cap: u32,
}
const _: () = assert!(size_of::<State>() == 32);
type Update = unsafe extern "system" fn(*mut c_void, *mut State) -> i32;
struct Session {
    object: IUnknown,
    update: Update,
}
impl Session {
    fn call(&self, mode: Option<u32>) -> bool {
        let mut state = State { size: 32, version: 1, mode: mode.unwrap_or_default(), control: ptr::null(), length: 0, cap: 0 };
        // SAFETY: the interface is owned by this thread; null requests one frame.
        matches!(unsafe { (self.update)(self.object.as_raw(), if mode.is_some() { &mut state } else { ptr::null_mut() }) }, 0 | 1)
    }
    fn open(card: &super::card::Card) -> Option<Self> {
        type Factory = unsafe extern "C" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
        let mut raw = ptr::null_mut();
        let id = GUID::from_u128(0x44085fbe_e839_40c5_bf38_0ebc5ab4d0a6);
        // SAFETY: only the AMD module already used by this device, documented factory and IID.
        unsafe {
            let lib = GetModuleHandleA(c"amdxc64.dll".as_ptr().cast());
            if lib.is_null() {
                return None;
            }
            let proc = GetProcAddress(lib, c"AmdExtD3DCreateInterface".as_ptr().cast())?;
            let create = std::mem::transmute::<unsafe extern "system" fn() -> isize, Factory>(proc);
            if create(card.device.as_raw(), &id, &mut raw) != 0 || raw.is_null() {
                return None;
            }
            let object = IUnknown::from_raw(raw);
            // IAmdExtAntiLagApi extends IUnknown with UpdateAntiLagState as its first method.
            let update = *(*raw.cast::<*const Update>()).add(3);
            let session = Self { object, update };
            (session.call(Some(2)) && session.call(Some(1))).then_some(session)
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.call(Some(2));
    }
}
/// Before input sampling. Frame generation needs additional driver markers, so leave it alone.
pub(super) fn before_input() {
    static ENABLE: OnceLock<bool> = OnceLock::new();
    if !*ENABLE.get_or_init(|| super::screen::on("LARP_AMD_ANTILAG2")) {
        return;
    }
    let Some(card) = super::card::get().filter(|c| c.vendor == 0x1002) else { return };
    thread_local!(static LOCAL:std::cell::RefCell<Option<Option<Session>>>=const{std::cell::RefCell::new(None)});
    LOCAL.with(|s| {
        let mut s = s.borrow_mut();
        if super::generate::wanted().unwrap_or_default() != 0 {
            *s = None;
            return;
        }
        let api = s.get_or_insert_with(|| {
            let api = Session::open(card);
            tracing::info!("AMD Anti-Lag 2: driver accepted = {}", api.is_some());
            api
        });
        if api.as_ref().is_some_and(|a| !a.call(None)) {
            *api = None;
            tracing::warn!("AMD Anti-Lag 2: frame refused");
        }
    });
}
