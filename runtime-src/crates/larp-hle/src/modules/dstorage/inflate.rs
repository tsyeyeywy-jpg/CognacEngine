//! The zlib stage of a request.
//!
//! A stream and its destination are both whole in memory, and the title's
//! streams fill their destination to the byte. That is the one case
//! libdeflate does, and it needs less time for it than zlib-rs (0.76 to 1.0 of
//! it by the kind of data; `larp-deflate` has the benchmark). Any other stream,
//! and any that libdeflate refuses, goes through zlib-rs as they all did before,
//! and its answer counts.
//!
//! Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! `crates/larp-hle/src/modules/dstorage.rs` and, for [`again`],
//! `dstorage/inflate_cache.rs` (its #820 and #827, reported by ifaftertime).

use std::cell::RefCell;
use std::os::windows::fs::FileExt;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use larp_deflate::Decompressor;

use super::stats::{self, Phase};
use super::{File, HRESULT, INVALID_DATA, Instance, Request, ZLIB};

/// Inflates a zlib stream into `out`, returning the bytes written. A stream
/// that ends short of `out` passes: the title's chunks fill it exactly, and
/// nothing says that is required. What it leaves of `out` then has no meaning.
pub(super) fn inflate(source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    let _zone = larp_tracy::zone!("dstorage: inflate");
    stats::timed(Phase::Inflate, || inflate_into(source, out))
}

fn inflate_into(source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    if whole(source, out) {
        return Ok(out.len());
    }
    streamed(source, out)
}

/// Unpacks with libdeflate a stream that fills `out` to the byte and whose
/// checksum is right. `false` for any other, with part of it in `out`.
fn whole(source: &[u8], out: &mut [u8]) -> bool {
    thread_local! {
        static WHOLE: RefCell<Option<Decompressor>> = const { RefCell::new(None) };
    }
    WHOLE.with_borrow_mut(|kept| {
        if kept.is_none() {
            *kept = Decompressor::new();
        }
        kept.as_mut().is_some_and(|d| d.zlib(source, out).is_ok())
    })
}

/// Unpacks a stream with zlib-rs, which takes one that ends short of `out`
/// as well.
fn streamed(source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    thread_local! {
        static INFLATE: RefCell<zlib_rs::Inflate> = RefCell::new(zlib_rs::Inflate::new(true, 15));
    }
    INFLATE.with_borrow_mut(|state| {
        state.reset(true);
        // `Inflate::decompress` cannot distinguish a valid empty stream from
        // an insufficient buffer when `avail_out == 0`, so use a 1-byte scratch
        // destination and verify `written <= out_len` afterward.
        let out_len = out.len();
        let mut scratch = [0u8; 1];
        let dest = if out_len == 0 { &mut scratch[..] } else { out };
        let (mut in_pos, mut out_pos) = (0usize, 0usize);
        let status = loop {
            match state.decompress(
                &source[in_pos..],
                &mut dest[out_pos..],
                zlib_rs::InflateFlush::NoFlush,
            ) {
                Ok(zlib_rs::Status::StreamEnd) => break Ok(zlib_rs::Status::StreamEnd),
                Ok(zlib_rs::Status::Ok) => {
                    let next_in = state.total_in() as usize;
                    let next_out = state.total_out() as usize;
                    if next_in == in_pos && next_out == out_pos {
                        break Ok(zlib_rs::Status::BufError);
                    }
                    in_pos = next_in;
                    out_pos = next_out;
                }
                other => break other,
            }
        };
        let written = state.total_out() as usize;
        match status {
            Ok(zlib_rs::Status::StreamEnd) if written <= out_len => Ok(written),
            other => {
                tracing::debug!(?other, "dstorage: zlib stream");
                Err(INVALID_DATA)
            }
        }
    })
}

/// The most a second read takes, packed or unpacked: both stand in memory
/// beside the destination for its time.
const AGAIN_MOST: usize = 32 << 20;
/// A stream's checksum, its last bytes: a record's size may leave them out.
const CHECKSUM: usize = 4;

/// For a request of zlib alone whose stream was refused, and which would fail
/// now: reads it once more from the file, with the four bytes behind it, and
/// unpacks it beside `out`. The read that went wrong once, and the record whose
/// size leaves out the end of its stream's checksum, are made good that way;
/// only a stream that is whole, has the right checksum and fills `out` counts,
/// and only then is `out` written. Else the reason, for the failure's log line.
#[cold]
pub(super) fn again(request: &Request, source: &[u8], out: &mut [u8]) -> Result<usize, &'static str> {
    if request.options != ZLIB {
        return Err("from the title's memory");
    }
    // SAFETY: a file object we created; `QueuedRequest` holds a reference on
    // it until the request finishes.
    let file = &unsafe { &*request.source.cast::<Instance<File>>() }.state.file;
    let found = read_again(source, out, |bytes| read_up_to(file, bytes, request.offset))?;
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let nth = TIMES.fetch_add(1, Relaxed) + 1;
    if nth <= 16 || nth.is_power_of_two() {
        tracing::warn!(
            offset = request.offset,
            source_size = request.source_size,
            destination_size = request.destination_size,
            cause = match found {
                Found::OtherBytes => "the first read gave other bytes",
                Found::Checksum => "the request's size leaves out the end of the stream's checksum",
            },
            nth,
            "dstorage: a zlib stream was refused and is good after a second read; nothing is lost"
        );
    }
    Ok(out.len())
}

/// What made a refused stream good.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    /// The file gave other bytes than the first time.
    OtherBytes,
    /// The same ones, and behind them the rest of the checksum.
    Checksum,
}

/// [`again`], with `read` to fill a buffer from the record's start on as far
/// as the file goes, which returns how much it got.
fn read_again(source: &[u8], out: &mut [u8], read: impl FnOnce(&mut [u8]) -> usize) -> Result<Found, &'static str> {
    if source.len() > AGAIN_MOST || out.len() > AGAIN_MOST {
        return Err("too large to be read again");
    }
    let mut fresh = vec![0; source.len() + CHECKSUM];
    let got = read(&mut fresh);
    if got < source.len() {
        return Err("the file could not be read again");
    }
    let mut unpacked = vec![0; out.len()];
    let good = streamed(&fresh[..got], &mut unpacked) == Ok(out.len());
    let same = fresh[..source.len()] == *source;
    if good {
        out.copy_from_slice(&unpacked);
        return Ok(if same { Found::Checksum } else { Found::OtherBytes });
    }
    Err(if !same {
        "read again, the file gave other bytes, no good stream either"
    } else if source.iter().all(|&b| b == 0) {
        "read again, the file holds only zeros there"
    } else {
        "read again, the file holds the same bytes"
    })
}

/// Fills `bytes` from `offset` on as far as `file` goes; how much it got.
fn read_up_to(file: &std::fs::File, bytes: &mut [u8], offset: u64) -> usize {
    let mut got = 0;
    while got < bytes.len() {
        match file.seek_read(&mut bytes[got..], offset + got as u64) {
            Ok(0) | Err(_) => break,
            Ok(n) => got += n,
        }
    }
    got
}

#[cfg(test)]
mod tests {
    use super::super::queue_tests::open_file_for_test;
    use super::super::{Destination, MEMORY_SOURCE, Served, execute, release};
    use super::*;
    use zlib_rs::{DeflateConfig, ReturnCode, Strategy};

    fn random(seed: u64) -> impl FnMut() -> u64 {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        }
    }

    /// `len` bytes of text, small numbers, noise and runs in turn.
    fn data(seed: u64, len: usize) -> Vec<u8> {
        let mut next = random(seed);
        let mut out = Vec::with_capacity(len + 64);
        while out.len() < len {
            match (out.len() >> 11) % 4 {
                0 => out.extend_from_slice([&b"vertex "[..], b"0.125, ", b"lod_high", b"\r\n"][(next() % 4) as usize]),
                1 => out.extend_from_slice(&((next() & 0x1ff) as u16).to_le_bytes()),
                2 => out.extend_from_slice(&next().to_le_bytes()),
                _ => out.resize(out.len() + 1 + (next() & 63) as usize, (next() & 3) as u8),
            }
        }
        out.truncate(len);
        out
    }

    /// Stored blocks, fixed codes, and dynamic ones of several makers.
    const MAKERS: [(i32, Strategy); 7] = [
        (0, Strategy::Default),
        (6, Strategy::Fixed),
        (1, Strategy::Default),
        (6, Strategy::Default),
        (9, Strategy::Default),
        (6, Strategy::HuffmanOnly),
        (6, Strategy::Rle),
    ];

    fn packed(data: &[u8], (level, strategy): (i32, Strategy)) -> Vec<u8> {
        let config = DeflateConfig { level, strategy, ..Default::default() };
        let mut out = vec![0; data.len() + data.len() / 8 + 1024];
        let (stream, code) = zlib_rs::compress_slice(&mut out, data, config);
        assert_eq!(code, ReturnCode::Ok);
        stream.to_vec()
    }

    /// The stream through the fast way alone, zlib-rs alone, and the two as a
    /// request has them, each into `len` bytes between others. The last two
    /// must agree in the answer and the bytes, and none may write outside its
    /// output. Returns the answer, the bytes and whether the fast way did it.
    fn both(source: &[u8], len: usize) -> (Result<usize, HRESULT>, Vec<u8>, bool) {
        const AROUND: usize = 400;
        let run = |by: &dyn Fn(&mut [u8]) -> Result<usize, HRESULT>| {
            let mut bytes = vec![0xa5; len + 2 * AROUND];
            let answer = by(&mut bytes[AROUND..AROUND + len]);
            assert!(bytes[..AROUND].iter().chain(&bytes[AROUND + len..]).all(|&b| b == 0xa5));
            bytes.truncate(AROUND + answer.unwrap_or(0));
            (answer, bytes.split_off(AROUND))
        };
        let (fast, _) = run(&|out| if whole(source, out) { Ok(out.len()) } else { Err(0) });
        let slow = run(&|out| streamed(source, out));
        let both = run(&|out| inflate_into(source, out));
        assert!(both == slow, "{:?} and {:?} for {} bytes into {len}", both.0, slow.0, source.len());
        if fast.is_ok() {
            assert_eq!(slow.0, Ok(len), "only a stream that fills its output is the fast way's");
        }
        (both.0, both.1, fast.is_ok())
    }

    #[test]
    fn a_stream_that_fits_is_unpacked_the_fast_way_to_the_same_bytes() {
        for len in [0, 1, 2, 3, 31, 32, 33, 257, 258, 259, 1000, 4096, 32_767, 32_768, 65_535, 65_536, 65_537, 300_001] {
            let data = data(len as u64, len);
            for maker in MAKERS {
                let mut stream = packed(&data, maker);
                let (answer, bytes, fast) = both(&stream, len);
                assert_eq!((answer, fast), (Ok(len), true), "{len} bytes, {maker:?}");
                assert!(bytes == data, "{len} bytes, {maker:?}");
                // What follows a stream is not the stream's.
                stream.extend([0xff, 0, 0x78, 0x9c, 7]);
                assert_eq!(both(&stream, len), (Ok(len), data.clone(), true), "{len} bytes, {maker:?}, more behind");
            }
        }
    }

    /// A stream that ends short of its output passes with the bytes it has, one
    /// that runs over it is refused: as with zlib-rs alone.
    #[test]
    fn a_stream_that_does_not_fit_is_left_to_zlib_rs() {
        for len in [0, 1, 300, 5000, 70_000] {
            let data = data(len as u64 + 7, len);
            for maker in MAKERS {
                let stream = packed(&data, maker);
                for more in [1, 2, 31, 258, 4096] {
                    assert_eq!(both(&stream, len + more), (Ok(len), data.clone(), false), "{len} and {more} more, {maker:?}");
                }
                for less in [1, 2, 258, 4096, len].into_iter().filter(|&less| 0 < less && less <= len) {
                    let (answer, _, fast) = both(&stream, len - less);
                    assert_eq!((answer, fast), (Err(INVALID_DATA), false), "{len} less {less}, {maker:?}");
                }
            }
        }
    }

    #[test]
    fn a_damaged_stream_gets_the_same_answer_and_the_next_one_is_unpacked() {
        let mut next = random(1);
        let small = data(3, 700);
        let large = data(4, 90_000);
        for data in [&small, &large] {
            for maker in MAKERS {
                let stream = packed(data, maker);
                let good = (Ok(data.len()), data.clone(), true);
                let cuts: Vec<usize> = if stream.len() < 1000 {
                    (0..stream.len()).collect()
                } else {
                    (0..40).map(|i| if i < 8 { stream.len() - 1 - i } else { next() as usize % stream.len() }).collect()
                };
                for cut in cuts {
                    let (answer, _, fast) = both(&stream[..cut], data.len());
                    assert_eq!((answer, fast), (Err(INVALID_DATA), false), "{maker:?} cut to {cut} of {}", stream.len());
                }
                assert_eq!(both(&stream, data.len()), good);
                for byte in stream.len() - 4..stream.len() {
                    let mut wrong = stream.clone();
                    wrong[byte] ^= 0x10;
                    let (answer, _, fast) = both(&wrong, data.len());
                    assert_eq!((answer, fast), (Err(INVALID_DATA), false), "{maker:?}, checksum");
                }
                // `both` compares the answers: whatever is wrong now, the fast
                // way must not take what zlib-rs refuses.
                for _ in 0..300 {
                    let mut wrong = stream.clone();
                    for _ in 0..1 + next() % 3 {
                        let bit = next() as usize % (8 * wrong.len());
                        wrong[bit / 8] ^= 1 << (bit % 8);
                    }
                    let _ = both(&wrong, data.len());
                }
                assert_eq!(both(&stream, data.len()), good);
            }
        }
        for len in 0..600 {
            let noise: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            let _ = both(&noise, 1000);
        }
    }

    /// A stand-in for a file: `bytes` behind each other, as much as fits.
    fn holds(bytes: &[u8]) -> impl FnOnce(&mut [u8]) -> usize + '_ {
        move |buffer: &mut [u8]| {
            let n = bytes.len().min(buffer.len());
            buffer[..n].copy_from_slice(&bytes[..n]);
            n
        }
    }

    #[test]
    fn a_stream_read_wrong_once_is_good_the_second_time() {
        let data = data(5, 20_000);
        let stream = packed(&data, (6, Strategy::Default));
        for at in [0, 100, stream.len() - 1] {
            let mut wrong = stream.clone();
            wrong[at] ^= 0xff;
            for behind in [&[][..], &[1, 2, 3, 4, 5, 6]] {
                let mut out = vec![0x77; data.len()];
                let file = [&stream[..], behind].concat();
                assert_eq!(read_again(&wrong, &mut out, holds(&file)), Ok(Found::OtherBytes));
                assert!(out == data);
            }
        }
    }

    /// The last one to four bytes of the stream lie behind the record.
    #[test]
    fn the_end_of_a_checksum_is_read_from_behind_the_record() {
        let data = data(6, 65_536);
        for maker in MAKERS {
            let stream = packed(&data, maker);
            for cut in 1..=4 {
                let record = &stream[..stream.len() - cut];
                assert_eq!(streamed(record, &mut vec![0; data.len()]), Err(INVALID_DATA));
                let mut out = vec![0x77; data.len()];
                let file = [&stream[..], b"the next record"].concat();
                assert_eq!(read_again(record, &mut out, holds(&file)), Ok(Found::Checksum), "{maker:?}, {cut}");
                assert!(out == data);
                // The file ends with the record, or other bytes follow.
                for file in [record.to_vec(), [record, &[0x55; 8]].concat()] {
                    let mut out = vec![0x77; data.len()];
                    let why = read_again(record, &mut out, holds(&file)).unwrap_err();
                    assert_eq!(why, "read again, the file holds the same bytes");
                    assert!(out.iter().all(|&b| b == 0x77), "only a good stream is written");
                }
            }
        }
    }

    #[test]
    fn a_stream_that_is_no_good_stays_refused_and_says_why() {
        let data = data(8, 3000);
        let stream = packed(&data, (6, Strategy::Default));
        let mut bad = stream.clone();
        bad[50] ^= 4;
        let mut worse = bad.clone();
        worse[51] ^= 4;
        let zeros = vec![0; 500];
        let refused = |source: &[u8], len: usize, file: &[u8]| {
            let mut out = vec![0x77; len];
            let why = read_again(source, &mut out, holds(file)).unwrap_err();
            assert!(out.iter().all(|&b| b == 0x77), "only a good stream is written");
            why
        };
        assert_eq!(refused(&bad, 3000, &bad), "read again, the file holds the same bytes");
        assert_eq!(refused(&bad, 3000, &worse), "read again, the file gave other bytes, no good stream either");
        assert_eq!(refused(&zeros, 3000, &zeros), "read again, the file holds only zeros there");
        assert_eq!(refused(&bad, 3000, &stream[..stream.len() - 1]), "the file could not be read again");
        // Good, but not what the request expects: it must fill the output.
        assert_eq!(refused(&bad, 3001, &stream), "read again, the file gave other bytes, no good stream either");
        assert_eq!(refused(&bad, 2999, &stream), "read again, the file gave other bytes, no good stream either");
    }

    #[test]
    fn a_large_request_is_not_read_again() {
        let never = |_: &mut [u8]| -> usize { unreachable!("read") };
        let large = vec![0; AGAIN_MOST + 1];
        assert_eq!(read_again(&large, &mut [0; 8], never), Err("too large to be read again"));
        assert_eq!(read_again(&[0; 8], &mut large.clone(), never), Err("too large to be read again"));
    }

    /// Whole requests against a file: a good record, one whose size leaves out
    /// the end of the checksum, one that is damaged in the file; and the same
    /// from memory, which is not read again.
    #[test]
    fn a_request_of_zlib_alone() {
        let data = data(9, 65_536);
        let stream = packed(&data, (6, Strategy::Default));
        let mut damaged = stream.clone();
        damaged[2000] ^= 8;
        let ahead = b"what is before it";
        let path = std::env::temp_dir().join(format!("larp-dstorage-inflate-{}", std::process::id()));
        std::fs::write(&path, [&ahead[..], &stream, &damaged, b"behind"].concat()).unwrap();
        let file = open_file_for_test(&path);

        let ask = |options: u64, source: *const std::ffi::c_void, offset: usize, size: usize| {
            let mut out = vec![0x77u8; data.len()];
            let request = Request {
                options,
                destination: out.as_mut_ptr().cast(),
                _page_offset: 0,
                destination_size: out.len() as u32,
                source: source.cast(),
                offset: offset as u64,
                source_size: size as u32,
                intermediate_size: 0,
                tag: 0,
                name: std::ptr::null(),
            };
            let served = execute(&request, Some(&Destination::Title));
            served.map(|served| {
                assert!(matches!(served, Served::Decoded));
                out
            })
        };
        let from_file = |offset, size| ask(ZLIB, file.cast_const().cast(), offset, size);
        for cut in 0..=4 {
            assert!(from_file(ahead.len(), stream.len() - cut).as_ref() == Ok(&data), "{cut} bytes left out");
        }
        assert!(from_file(ahead.len(), stream.len() - 5) == Err(INVALID_DATA));
        assert!(from_file(ahead.len() + stream.len(), damaged.len()) == Err(INVALID_DATA));
        let from_memory = |bytes: &[u8]| ask(ZLIB | MEMORY_SOURCE, bytes.as_ptr().cast(), 0, bytes.len());
        assert!(from_memory(&stream).as_ref() == Ok(&data));
        assert!(from_memory(&stream[..stream.len() - 1]) == Err(INVALID_DATA));

        assert_eq!(release::<File>(file), 0);
        std::fs::remove_file(&path).unwrap();
    }
}
