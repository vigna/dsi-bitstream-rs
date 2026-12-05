/*
 * SPDX-FileCopyrightText: 2026 Tommaso Fontana
 *
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 */

//! Decoders must not read past the end of the code they decode: on a
//! streaming backend such a read can block waiting for data that has not been
//! produced yet, or lose bytes on an error.

#![cfg(feature = "std")]

use dsi_bitstream::prelude::*;
use std::io::Read;

/// A reader that panics on any read past the end of its data.
struct NoReadPastEnd<'a>(&'a [u8]);

impl Read for NoReadPastEnd<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        assert!(!self.0.is_empty(), "read past the end of the stream");
        let n = buf.len().min(self.0.len());
        buf[..n].copy_from_slice(&self.0[..n]);
        self.0 = &self.0[n..];
        Ok(n)
    }
}

/// Writes `$values` with `$write`, checks that they fill whole words, and
/// decodes them with `$read` from a reader that panics past the end.
macro_rules! check {
    ($E:ty, $W:ty, $values:expr, $write:ident($($wa:expr),*), $read:ident($($ra:expr),*)) => {{
        let values: &[u64] = $values;
        let mut words = Vec::<$W>::new();
        let mut w = BufBitWriter::<$E, _>::new(MemWordWriterVec::new(&mut words));
        let bits: usize = values
            .iter()
            .map(|&v| w.$write(v, $($wa),*).unwrap())
            .sum();
        drop(w);
        assert_eq!(bits, words.len() * core::mem::size_of::<$W>() * 8, "the codes must fill whole words");
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
        let mut r = BufBitReader::<$E, _>::new(WordAdapter::<$W, _>::new(NoReadPastEnd(&bytes)));
        for &v in values {
            assert_eq!(r.$read($($ra),*).unwrap(), v);
        }
    }};
}

macro_rules! check_all {
    ($values:expr, $write:ident($($wa:expr),*), $read:ident($($ra:expr),*)) => {
        check!(BE, u16, $values, $write($($wa),*), $read($($ra),*));
        check!(LE, u16, $values, $write($($wa),*), $read($($ra),*));
        check!(BE, u32, $values, $write($($wa),*), $read($($ra),*));
        check!(LE, u32, $values, $write($($wa),*), $read($($ra),*));
        check!(BE, u64, $values, $write($($wa),*), $read($($ra),*));
        check!(LE, u64, $values, $write($($wa),*), $read($($ra),*));
    };
}

#[test]
fn test_minimal_binary() {
    // With u = 5, values 0, 1, and 2 take two bits, 3 and 4 three bits. Pad
    // with two-bit codes to a multiple of 64 bits, so that the stream ends
    // with a code that has no further bit.
    let mut values: Vec<u64> = (0..20).map(|i| i % 5).collect();
    let len = |v: &[u64]| -> usize { v.iter().map(|&x| len_minimal_binary(x, 5)).sum() };
    if len(&values) % 2 == 1 {
        values.push(3);
    }
    while len(&values) % 64 != 0 {
        values.push(0);
    }
    check_all!(&values, write_minimal_binary(5), read_minimal_binary(5));
}

#[test]
fn test_vbyte() {
    // Codes of every length up to the maximum, padded with one-byte codes to
    // a multiple of eight bytes, so that the stream ends with a one-byte code.
    let mut values = vec![0, u64::MAX];
    let mut bound = 0_u64;
    for k in 1..9 {
        bound += 1 << (7 * k);
        values.extend([bound - 1, bound]);
    }
    let len = |v: &[u64]| -> usize { v.iter().map(|&x| byte_len_vbyte(x)).sum() };
    while len(&values) % 8 != 0 {
        values.push(0);
    }
    check_all!(&values, write_vbyte_be(), read_vbyte_be());
    check_all!(&values, write_vbyte_le(), read_vbyte_le());
}
