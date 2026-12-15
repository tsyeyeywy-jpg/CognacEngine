//! BCPack: lossless packing of BC1-BC7 block streams, as the console's
//! DirectStorage hardware unpacks them. Decode only; BC2 is left out (no
//! title data uses it).
//!
//! A packed stream has no header. It is 12 or 16 interleaved rANS *lanes*;
//! each lane is a run of fragments (header byte, length, payload) coded with
//! one of 128 static models, and a fixed schedule decides which lane takes
//! the next input byte. The lanes' symbols form one record per block: two
//! back references (to one of the last 256 blocks, or to a per-format
//! dictionary that stands in for blocks -1 to -255) and the residuals of the
//! endpoints and indices against them. The models, the index rank tables,
//! the BC7 control codes and the dictionaries are constants of the format,
//! kept in `bcpack-tables.bin` beside this file ([`Tables::builtin`]).
//!
//! The work is done by Sergey Aksenov's `fast-bcpack` (made from Ahmet
//! Dedeler's bcpack-rs), which steps all the lanes at once where the CPU has
//! AVX2. The decoder that stood here before, one lane at a time, is what the
//! tests compare it with (`bcpack/reference.rs`).
//!
//! The storage module keeps decoded blocks across runs and builds
//! (`larp-hle`, `dstorage/store.rs`), under a name that changes with their
//! bytes and not with this source ([`DECODED_BY`]).
//!
//! Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! `crates/larp-formats/src/bcpack.rs` (its #470, by Sergey Aksenov).

pub use fast_bcpack::Error;
use fast_bcpack::{TABLES_SIZE, bc6h, bc7, format::Mode, rans};

/// The tables larp ships with: 128 x 9 u16 model frequencies, the rank tables,
/// the BC7 control words and 255 dictionary entries per format
/// (`fast_bcpack::Tables::parse` has the layout).
const BUILTIN: &[u8] = include_bytes!("bcpack-tables.bin");

/// The format's constant tables.
pub struct Tables(fast_bcpack::Tables);

impl Tables {
    /// The tables larp ships with.
    pub fn builtin() -> Result<Tables, Error> {
        Tables::parse_with(BUILTIN, old_bc7_reading())
    }

    /// Reads the table file, with the BC7 dictionary's indices read as before
    /// the fix when `old_bc7` is set (see [`old_bc7_reading`]).
    fn parse_with(bytes: &[u8], old_bc7: bool) -> Result<Tables, Error> {
        if !old_bc7 || bytes.len() != TABLES_SIZE {
            return fast_bcpack::Tables::parse(bytes).map(Tables);
        }
        // The last of the file are the BC7 entries: 50 bytes of endpoints, two
        // index widths, 32 indices. The old reading skipped the first index and
        // took the rest one pixel early.
        const INDICES: usize = 50 + 2;
        const ENTRY: usize = INDICES + 32 * 2;
        let mut bytes = bytes.to_vec();
        for entry in bytes[TABLES_SIZE - 255 * ENTRY..].chunks_exact_mut(ENTRY) {
            entry.copy_within(INDICES + 2.., INDICES);
            entry[ENTRY - 2..].fill(0);
        }
        fast_bcpack::Tables::parse(&bytes).map(Tables)
    }
}

/// `COGNAC_BCPACK_OLD_BC7=1`: read the BC7 dictionary's indices as before the
/// fix (skip the word after the widths, 31 indices), for an A/B. Off by
/// default: that reading differs from the console's decoder.
pub fn old_bc7_reading() -> bool {
    std::env::var_os("COGNAC_BCPACK_OLD_BC7").is_some_and(|v| v == "1")
}

/// The name of what this decoder writes, for whoever keeps it across builds:
/// the storage module's store of decoded blocks (`larp-hle`,
/// `dstorage/store.rs`) carries these 32 bytes in its files, and one that
/// carries others is emptied.
///
/// It stands for the output of [`decode`] and for nothing else. Give it another
/// value, and take the old ones off the lists of [`decoded_by`], in the commit
/// that changes an output byte, and in no other: every player's store is emptied
/// by it, and textures come late until that has filled again (hundreds of
/// megabytes, minutes of driving). Another decoder that writes the same bytes
/// keeps the name. The test `the_name_stands_for_what_the_decoder_writes`
/// holds the two together.
///
/// Until 15 December 2026 the bytes were computed: the BLAKE3 of this file's
/// text, the tables and the reading of the BC7 dictionary. A changed comment
/// emptied the store, and so did a checkout with other line endings, so that the
/// one decoder went by two names. This is the one of the builds players have
/// (commit 4d34859 from a checkout with CRLF line endings).
pub const DECODED_BY: [u8; 32] = hex(b"47eae02f9fde4006659b42a569d97cbac76653b565780fc47f7120c885532bd4");

/// The names that stand for what [`decode`] writes: the first to write down,
/// both good to read (the second is the same decoder from a checkout with LF
/// line endings). With the BC7 dictionary read the old way
/// ([`old_bc7_reading`]) the blocks differ, and so do the names.
pub fn decoded_by(old_bc7: bool) -> &'static [[u8; 32]; 2] {
    static NOW: [[u8; 32]; 2] = [
        DECODED_BY,
        hex(b"913d4d43c67dbb2f2f571ee9a1410152cccdbc719021a02a92637f1b0de8fa62"),
    ];
    static OLD_BC7: [[u8; 32]; 2] = [
        hex(b"32a898788668aae14a50a3b9526fa7f8540f16273db6a0bddd5ce06295c2563c"),
        hex(b"11806b0dfac062dae670a49c59b9b0fe3b25e7fbbe4794d8d951d910a9fe0234"),
    ];
    if old_bc7 { &OLD_BC7 } else { &NOW }
}

/// 32 bytes written as 64 lower-case hexadecimal digits.
const fn hex(digits: &[u8; 64]) -> [u8; 32] {
    const fn digit(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("not a hexadecimal digit"),
        }
    }
    let mut bytes = [0; 32];
    let mut i = 0;
    while i < 32 {
        bytes[i] = digit(digits[2 * i]) << 4 | digit(digits[2 * i + 1]);
        i += 1;
    }
    bytes
}

/// Unpacks `src` (BC number `bc`, 1 and 3-7) into `dst`, whose length gives
/// the block count. The stream carries no size: bytes after the last one the
/// lanes need are ignored, a stream that runs out is an error.
pub fn decode(bc: u8, src: &[u8], dst: &mut [u8], tables: &Tables) -> Result<(), Error> {
    match fast_bcpack::decode(bc, src, dst, &tables.0) {
        Err(error) if matches!(bc, 6 | 7) && !dst.is_empty() && dst.len().is_multiple_of(16) => {
            decode_controls(bc, src, dst, &tables.0, error)
        }
        done => done,
    }
}

/// For a BC6H or BC7 stream the crate refuses: it takes a control code of BC7
/// whose tenth bit is set for an unknown one, where the bit has no meaning, and
/// gives nothing of a stream with a code that stands for nothing, where the
/// blocks before it are good. Decodes the one whole and the other up to there.
/// Costs nothing until a stream is refused.
#[cold]
fn decode_controls(
    bc: u8,
    src: &[u8],
    dst: &mut [u8],
    tables: &fast_bcpack::Tables,
    error: Error,
) -> Result<(), Error> {
    let mode = if bc == 6 { Mode::Bc6h } else { Mode::Bc7 };
    // Two symbols a block and lane.
    let Ok(mut lanes) = rans::decode_slice(src, mode.alphabet_bits(), dst.len() / 8) else {
        return Err(error);
    };
    let unknown = lanes.lane(15).chunks_exact(2).position(|pair| {
        if bc == 6 {
            pair[0] >= 14
        } else {
            tables.bc7.control[bc7::control_code(pair[0], pair[1])].is_none()
        }
    });
    if let Some(block) = unknown {
        if block == 0 {
            return Err(error);
        }
        // The symbols stand lane after lane: keep those of the blocks before.
        let keep = block * 2;
        for lane in 1..lanes.lanes {
            let start = lane * lanes.target;
            lanes.symbols.copy_within(start..start + keep, lane * keep);
        }
        lanes.target = keep;
        lanes.symbols.truncate(lanes.lanes * keep);
    }
    let blocks = if bc == 6 {
        bc6h::assemble(&lanes, &tables.bc6h)?.blocks
    } else {
        bc7::assemble(&lanes, &tables.bc7).blocks
    };
    dst[..blocks.len()].copy_from_slice(&blocks);
    if unknown.is_some() { Err(error) } else { Ok(()) }
}

#[cfg(test)]
mod parity;
#[cfg(test)]
mod reference;
