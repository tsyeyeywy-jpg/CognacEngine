//! zlib streams unpacked whole, in one call, with libdeflate 1.27 (Eric
//! Biggers, MIT), which `build.rs` builds from its sources.
//!
//! Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! `crates/larp-deflate`.

use std::ffi::c_void;

unsafe extern "C" {
    fn libdeflate_alloc_decompressor() -> *mut c_void;
    fn libdeflate_free_decompressor(d: *mut c_void);
    fn libdeflate_zlib_decompress_ex(
        d: *mut c_void,
        input: *const c_void,
        in_nbytes: usize,
        out: *mut c_void,
        out_nbytes_avail: usize,
        actual_in_nbytes_ret: *mut usize,
        actual_out_nbytes_ret: *mut usize,
    ) -> i32;
}

/// Why a stream was not unpacked (`enum libdeflate_result`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// No zlib stream, one cut short or damaged, or its checksum is wrong.
    Bad,
    /// A good stream that yields less than the output's size.
    Short,
    /// It yields more than the output holds (what follows was not looked at).
    Long,
}

/// libdeflate's decompressor: some 12 KB of tables, one per thread.
pub struct Decompressor(*mut c_void);

impl Decompressor {
    /// `None` when there is no memory for it.
    pub fn new() -> Option<Decompressor> {
        // SAFETY: a plain call; null when out of memory.
        let d = unsafe { libdeflate_alloc_decompressor() };
        (!d.is_null()).then_some(Decompressor(d))
    }

    /// Unpacks the zlib stream at the start of `input`, which must fill `out`
    /// to the byte, and checks its Adler-32. Bytes of `input` after the stream
    /// are left alone. After an error `out` holds part of the stream, and
    /// after [`Error::Short`] bytes of no meaning behind its end too.
    pub fn zlib(&mut self, input: &[u8], out: &mut [u8]) -> Result<(), Error> {
        let mut used = 0;
        // SAFETY: a live decompressor, used by one thread at a time (`&mut`);
        // it reads at most `input.len()` bytes and writes at most `out.len()`.
        // No place for the output's size: the stream must have the output's.
        let result = unsafe {
            libdeflate_zlib_decompress_ex(
                self.0,
                input.as_ptr().cast(),
                input.len(),
                out.as_mut_ptr().cast(),
                out.len(),
                &mut used,
                std::ptr::null_mut(),
            )
        };
        match result {
            0 => Ok(()),
            2 => Err(Error::Short),
            3 => Err(Error::Long),
            _ => Err(Error::Bad),
        }
    }
}

impl Drop for Decompressor {
    fn drop(&mut self) {
        // SAFETY: the decompressor this owns.
        unsafe { libdeflate_free_decompressor(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Python's `zlib.compress(b"hello hello hello hello")`, then three bytes
    /// that are not the stream's.
    const HELLO: [u8; 19] = [
        0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x27, 0x01, 0x68, 0x03, 0x08, 0xb1, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn a_stream_fills_its_output_to_the_byte_or_is_refused() {
        let text = b"hello hello hello hello";
        let stream = &HELLO[..16];
        let mut d = Decompressor::new().unwrap();
        let mut out = [0xaa_u8; 32];
        for input in [stream, &HELLO[..]] {
            out.fill(0xaa);
            assert_eq!(d.zlib(input, &mut out[..text.len()]), Ok(()));
            assert_eq!(&out[..text.len()], text);
            assert!(out[text.len()..].iter().all(|&b| b == 0xaa), "nothing behind the output is written");
        }
        assert_eq!(d.zlib(stream, &mut out), Err(Error::Short));
        assert_eq!(d.zlib(stream, &mut out[..text.len() - 1]), Err(Error::Long));
        assert_eq!(d.zlib(stream, &mut []), Err(Error::Long));
        // Cut short in the checksum and in the data, a wrong checksum, no stream.
        for input in [&stream[..15], &stream[..5], &[], &[0; 16]] {
            assert_eq!(d.zlib(input, &mut out[..text.len()]), Err(Error::Bad), "{input:?}");
        }
        let mut wrong = HELLO;
        wrong[15] ^= 1;
        assert_eq!(d.zlib(&wrong, &mut out[..text.len()]), Err(Error::Bad));
        // It is good for the next stream after an error.
        out.fill(0xaa);
        assert_eq!(d.zlib(stream, &mut out[..text.len()]), Ok(()));
        assert_eq!(&out[..text.len()], text);
    }

    /// An empty stream fills an empty output.
    #[test]
    fn an_empty_stream() {
        let empty = [0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01];
        let mut d = Decompressor::new().unwrap();
        assert_eq!(d.zlib(&empty, &mut []), Ok(()));
        assert_eq!(d.zlib(&empty, &mut [0]), Err(Error::Short));
    }

    /// The kinds of data the benchmark measures, as a title's resources have
    /// them: what a model is made of, half floats, text, noise (a texture packed
    /// already) and runs.
    const KINDS: [&str; 5] = ["vertices and indices", "half floats", "text", "noise", "runs"];

    /// `size` bytes of `KINDS[kind]`, or where that is `None` of all of them,
    /// 64 KiB of each in turn.
    fn data_of(kind: Option<usize>, size: usize) -> Vec<u8> {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let words: [&[u8]; 8] = [b"vertex ", b"normal ", b"0.125, ", b"texture", b"lod_high", b"\r\n", b"matrix ", b"0000"];
        let mut data = Vec::with_capacity(size + 64);
        while data.len() < size {
            match kind.unwrap_or((data.len() >> 16) % KINDS.len()) {
                0 if data.len() & 0x8000 == 0 => {
                    // A vertex: a place that changes little from the last, a
                    // packed normal, one colour.
                    for axis in 0..3 {
                        let place = (data.len() >> axis) as f32 * 0.001 + (next() & 63) as f32 * 0.01;
                        data.extend_from_slice(&place.to_le_bytes());
                    }
                    data.extend_from_slice(&(0x8080_8000_u32 | (next() & 0xff) as u32).to_le_bytes());
                    data.extend_from_slice(&u32::MAX.to_le_bytes());
                }
                0 => {
                    let at = (data.len() / 6) as u16;
                    for corner in [0, 1 + (next() & 1) as u16, 2 + (next() & 7) as u16] {
                        data.extend_from_slice(&at.wrapping_add(corner).to_le_bytes());
                    }
                }
                1 => data.extend_from_slice(&(0x3800 | (next() & 0x1ff) as u16).to_le_bytes()),
                2 => data.extend_from_slice(words[(next() % 8) as usize]),
                3 => data.extend_from_slice(&next().to_le_bytes()),
                _ => data.resize(data.len() + 1 + (next() & 63) as usize, (next() & 7) as u8),
            }
        }
        data.truncate(size);
        data
    }

    /// Both ways in turn, so that what else the PC does falls on both. The size
    /// is that of the largest request seen in play (4,715,991 bytes that unpack
    /// to 13,369,344).
    /// `cargo test --release -p larp-deflate -- --ignored --nocapture`
    #[test]
    #[ignore = "benchmark"]
    fn benchmark_against_zlib_rs() {
        use std::time::{Duration, Instant};
        const SIZE: usize = 13_369_344;
        const TIMES: usize = 41;
        eprintln!("{SIZE} bytes of output, {TIMES} times each, in turn; ms: median (fastest to slowest)");
        for kind in std::iter::once(None).chain((0..KINDS.len()).map(Some)) {
            let data = data_of(kind, SIZE);
            let mut packed = vec![0; zlib_rs::compress_bound(SIZE)];
            let (stream, code) = zlib_rs::compress_slice(&mut packed, &data, Default::default());
            assert_eq!(code, zlib_rs::ReturnCode::Ok);
            let mut out = vec![0; SIZE];
            let mut took: [Vec<Duration>; 2] = Default::default();
            let mut state = zlib_rs::Inflate::new(true, 15);
            let mut d = Decompressor::new().unwrap();
            for _ in 0..TIMES {
                let start = Instant::now();
                state.reset(true);
                let status = state.decompress(stream, &mut out, zlib_rs::InflateFlush::NoFlush);
                took[0].push(start.elapsed());
                assert!(status == Ok(zlib_rs::Status::StreamEnd) && out == data);
                out.fill(0);
                let start = Instant::now();
                let result = d.zlib(stream, &mut out);
                took[1].push(start.elapsed());
                assert!(result == Ok(()) && out == data);
                out.fill(0);
            }
            let ms = |d: Duration| d.as_secs_f64() * 1e3;
            let said = took.each_mut().map(|t| {
                t.sort();
                format!("{:.2} ({:.2} to {:.2})", ms(t[TIMES / 2]), ms(t[0]), ms(t[TIMES - 1]))
            });
            eprintln!(
                "{} of {} bytes: zlib-rs {}, libdeflate {}; {:.2} of the time at the median, {:.2} at the fastest",
                kind.map_or("all in turn", |k| KINDS[k]),
                stream.len(),
                said[0],
                said[1],
                ms(took[1][TIMES / 2]) / ms(took[0][TIMES / 2]),
                ms(took[1][0]) / ms(took[0][0]),
            );
        }
    }
}
