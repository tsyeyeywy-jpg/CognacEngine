//! When the title updates where a thing stands, it packs the step from the place before into a word of the thing
//! (+0xf4), from which the ray-traced scene's records get it. A thing that was just made has no place before: that
//! matrix is all zero until the end of its first update. Its first step is then its whole way from the middle of
//! the world. The traced shadows take a large step for movement and throw away what they have gathered, and a thing
//! that rests is not updated again, so its shadows stay grainy.
//!
//! Where there is no place before, the step is none. `LARP_FIX_FIRST_MOVE=0` turns it off.

use super::edits::{Edit, How, apply};
use crate::engine::title_code::Site;

/// `mov [rdi+0xf4], eax`, and what follows: a jump to where `rcx` and the flags are made anew.
const STORE: Site = Site { at: 0x8_FBD8, bytes: &[0x89, 0x87, 0xF4, 0, 0, 0, 0xEB, 0x05, 0x4C, 0x85, 0xE8, 0x74, 0x2F] };
const STORE_LEN: usize = 6;

/// `eax` is the packed step, `rdi` the thing, `rsi` a copy of its matrix before, with the place at +0x30: three
/// coordinates and the cell they count from. All sixteen bytes are zero only where nothing was written yet.
#[rustfmt::skip]
const STUB: [u8; 24] = [
    0x31, 0xC9,                         // xor ecx, ecx
    0x48, 0x83, 0x7E, 0x30, 0x00,       // cmp qword [rsi+0x30], 0
    0x75, 0x08,                         // jne the store
    0x48, 0x83, 0x7E, 0x38, 0x00,       // cmp qword [rsi+0x38], 0
    0x0F, 0x44, 0xC1,                   // cmove eax, ecx
    0x89, 0x87, 0xF4, 0x00, 0x00, 0x00, // mov [rdi+0xf4], eax
    0xC3,                               // ret
];

pub(super) fn sites() -> Vec<&'static Site> {
    vec![&STORE]
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: a whole instruction that is entered only at its start; the stub changes what it changes, and `rcx`
    // and the flags, which nothing behind it reads.
    unsafe { apply(base, &[Edit { site: &STORE, how: How::Stub(STORE_LEN, STUB.to_vec()) }]) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    /// `(step, thing, matrix)`: brought to the title's registers, then its store.
    type Update = extern "system" fn(u32, *mut u8, *const [u32; 16]);

    #[test]
    fn only_a_thing_without_a_place_before_has_not_moved() {
        let image = Image::new(&[&STORE]);
        // SAFETY: the test's own image, of which nothing runs yet.
        unsafe { place(image.base) }.unwrap();
        #[rustfmt::skip]
        let before = [
            0x56, 0x57,             // push rsi; push rdi
            0x48, 0x83, 0xEC, 0x28, // sub rsp, 0x28
            0x89, 0xC8,             // mov eax, ecx
            0x48, 0x89, 0xD7,       // mov rdi, rdx
            0x4C, 0x89, 0xC6,       // mov rsi, r8
        ];
        image.write(STORE.at - before.len(), &before);
        // add rsp, 0x28; pop rdi; pop rsi; ret
        image.write(STORE.at + STORE_LEN, &[0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3]);
        // SAFETY: the code just written, for this signature.
        let update: Update = unsafe { std::mem::transmute(image.base + STORE.at - before.len()) };

        const STEP: u32 = 0xDEAD_BEEF;
        let step = |matrix: [u32; 16]| {
            let mut thing = [0x5Au8; 0x100];
            update(STEP, thing.as_mut_ptr(), &matrix);
            assert!(thing[..0xF4].iter().chain(&thing[0xF8..]).all(|&b| b == 0x5A));
            u32::from_le_bytes(thing[0xF4..0xF8].try_into().unwrap())
        };
        // Whatever the rest of the matrix says: a place of zero in all four words is none.
        let mut none = [7u32; 16];
        none[12..].fill(0);
        assert_eq!(step(none), 0);
        for word in 12..16 {
            for bit in [0, 15, 16, 31] {
                let mut there = none;
                there[word] = 1 << bit;
                assert_eq!(step(there), STEP, "word {word}, bit {bit}");
            }
        }
    }
}
