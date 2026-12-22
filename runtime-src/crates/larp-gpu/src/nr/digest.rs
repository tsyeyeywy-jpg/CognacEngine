//! Windows CNG stream digest from Cognac Next (GPL-3.0), adapted to NVIDIA's signed model.
use std::ffi::c_void;
use std::io::Read;
use std::ptr::{null, null_mut};

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptCreateHash(
        algorithm: *mut c_void,
        out: *mut *mut c_void,
        object: *mut u8,
        len: u32,
        secret: *const u8,
        secret_len: u32,
        flags: u32,
    ) -> i32;
    fn BCryptHashData(hash: *mut c_void, data: *const u8, len: u32, flags: u32) -> i32;
    fn BCryptFinishHash(hash: *mut c_void, out: *mut u8, len: u32, flags: u32) -> i32;
    fn BCryptDestroyHash(hash: *mut c_void) -> i32;
}

struct Hash(*mut c_void);
impl Drop for Hash {
    fn drop(&mut self) {
        // SAFETY: the unique handle from BCryptCreateHash.
        unsafe { BCryptDestroyHash(self.0) };
    }
}

pub(crate) fn sha256(mut reader: impl Read) -> Option<String> {
    use std::fmt::Write;
    // Windows 10+ pseudo-handle (bcrypt.h). CNG owns the hash object buffer.
    const BCRYPT_SHA256_ALG_HANDLE: *mut c_void = 65 as _;
    let mut raw = null_mut();
    // SAFETY: writable output, no caller storage or key.
    if unsafe {
        BCryptCreateHash(
            BCRYPT_SHA256_ALG_HANDLE,
            &mut raw,
            null_mut(),
            0,
            null(),
            0,
            0,
        )
    } < 0
    {
        return None;
    }
    let hash = Hash(raw);
    let mut buf = vec![0; 256 * 1024];
    loop {
        let len = reader.read(&mut buf).ok()?;
        if len == 0 {
            break;
        }
        // SAFETY: the first len bytes were filled by this read.
        if unsafe { BCryptHashData(hash.0, buf.as_ptr(), len as u32, 0) } < 0 {
            return None;
        }
    }
    let mut bytes = [0u8; 32];
    // SAFETY: a SHA-256 hash and exactly 32 writable bytes.
    if unsafe { BCryptFinishHash(hash.0, bytes.as_mut_ptr(), 32, 0) } < 0 {
        return None;
    }
    let mut hex = String::with_capacity(64);
    for byte in bytes {
        write!(&mut hex, "{byte:02X}").ok()?;
    }
    Some(hex)
}
