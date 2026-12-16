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

/// [`GolombRead::read_golomb_param`] reading the remainder without a branch,
/// as a method without generic arguments, for the macros.
trait ReadGolombBranchless<E: Endianness>: GolombRead<E> {
    fn read_golomb_branchless(&mut self, b: u64) -> Result<u64, Self::Error> {
        self.read_golomb_param::<true>(b)
    }
}

impl<E: Endianness, B: GolombRead<E>> ReadGolombBranchless<E> for B {}

#[test]
fn test_golomb() {
    for b in [3, 5, 6, 7, 9, 10, 15, 17, 257] {
        let mut values: Vec<u64> = (0..3 * b).collect();
        // A last code with remainder zero, which has no further bit, and a
        // unary part that makes the codes fill a multiple of 64 bits.
        let len: usize = values.iter().map(|&x| len_golomb(x, b)).sum();
        let q = (64 - (len + len_golomb(0, b)) % 64) % 64;
        values.push(u64::try_from(q).unwrap() * b);
        check_all!(&values, write_golomb(b), read_golomb(b));
        check_all!(&values, write_golomb(b), read_golomb_branchless(b));
    }
}

/// The error of [`FrameReader`].
#[derive(Debug)]
struct EndOfFrame;

impl std::fmt::Display for EndOfFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("end of frame")
    }
}

impl std::error::Error for EndOfFrame {}

/// A big-endian reader over a frame of bits that, like a reader checking the
/// readiness of its source on every call, fails any call made at the end of
/// the frame, even one reading zero bits.
struct FrameReader {
    bits: Vec<bool>,
    pos: usize,
}

impl FrameReader {
    fn check(&self, n: usize) -> Result<(), EndOfFrame> {
        if self.pos == self.bits.len() || self.pos + n > self.bits.len() {
            return Err(EndOfFrame);
        }
        Ok(())
    }

    /// The next `n` bits, zero-extended past the end of the frame.
    fn get(&self, n: usize) -> u64 {
        (self.pos..self.pos + n).fold(0, |acc, i| {
            (acc << 1) | u64::from(self.bits.get(i).copied().unwrap_or(false))
        })
    }
}

impl BitRead<BE> for FrameReader {
    type Error = EndOfFrame;
    type PeekWord = u64;
    const PEEK_BITS: usize = 64;

    fn read_bits(&mut self, num_bits: usize) -> Result<u64, Self::Error> {
        self.check(num_bits)?;
        let value = self.get(num_bits);
        self.pos += num_bits;
        Ok(value)
    }

    fn peek_bits(&mut self, n: usize) -> Result<u64, Self::Error> {
        self.check(0)?;
        Ok(self.get(n))
    }

    fn skip_bits(&mut self, n: usize) -> Result<(), Self::Error> {
        self.check(n)?;
        self.pos += n;
        Ok(())
    }

    fn skip_bits_after_peek(&mut self, n: usize) {
        self.pos += n;
    }

    fn read_unary(&mut self) -> Result<u64, Self::Error> {
        self.check(1)?;
        let zeros = self.bits[self.pos..]
            .iter()
            .position(|&bit| bit)
            .ok_or(EndOfFrame)?;
        self.pos += zeros + 1;
        Ok(u64::try_from(zeros).unwrap())
    }
}

/// Codes that end exactly at the end of a [`FrameReader`] frame decode: a
/// decoder that made a further call, even one reading zero bits, would fail.
#[test]
fn test_no_call_past_end_of_frame() {
    macro_rules! check {
        ($values:expr, $write:ident($($wa:expr),*), $read:ident($($ra:expr),*)) => {{
            let values: &[u64] = $values;
            let mut words = Vec::<u64>::new();
            let mut w = BufBitWriter::<BE, _>::new(MemWordWriterVec::new(&mut words));
            let len: usize = values.iter().map(|&v| w.$write(v, $($wa),*).unwrap()).sum();
            drop(w);
            // The writer stores each word in big-endian byte order.
            let bits = (0..len)
                .map(|i| u64::from_be(words[i / 64]) >> (63 - i % 64) & 1 == 1)
                .collect();
            let mut r = FrameReader { bits, pos: 0 };
            for &v in values {
                assert_eq!(r.$read($($ra),*).unwrap(), v);
            }
            assert_eq!(r.pos, len);
        }};
    }
    // Each list ends with a codeword that has no further bit.
    check!(
        &[4, 3, 2, 0],
        write_minimal_binary(5),
        read_minimal_binary(5)
    );
    for b in [3, 5, 6, 7, 9, 10, 15, 17, 257] {
        let values: Vec<u64> = (0..2 * b).chain([0]).collect();
        check!(&values, write_golomb(b), read_golomb(b));
        check!(&values, write_golomb(b), read_golomb_branchless(b));
    }
}
