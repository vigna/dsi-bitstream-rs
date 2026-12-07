/*
 * SPDX-FileCopyrightText: 2023 Tommaso Fontana
 * SPDX-FileCopyrightText: 2023 Inria
 * SPDX-FileCopyrightText: 2023 Sebastiano Vigna
 *
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 */

//! Minimal binary codes.
//!
//! A minimal binary code with upper bound *u* > 0 (AKA [truncated binary
//! encoding]) is an optimal prefix-free code for the first *u* natural numbers
//! with uniform distribution.
//!
//! There are several such codes, and the one implemented here is defined as
//! follows: let *s* = ⌈log₂*u*⌉; then, given *x* < *u*, if *x* <
//! 2*ˢ* − *u* then *x* is coded as the binary representation of *x*
//! in *s* − 1 bits; otherwise, *x* is coded as the binary representation of *x*
//! − *u* + 2*ˢ* in *s* bits.
//!
//! The supported range for *u* is [1 . . 2⁶⁴). Note that calling any method
//! with *u* = 0 will cause an arithmetic error.
//!
//! See the [codes module documentation] for some elaboration on the difference
//! between the big-endian and little-endian versions of the codes.
//!
//! [truncated binary encoding]: https://en.wikipedia.org/wiki/Truncated_binary_encoding
//! [codes module documentation]: crate::codes

use crate::traits::*;

/// Returns the length of the minimal binary code for `n` with upper bound `u`.
#[must_use]
#[inline(always)]
pub const fn len_minimal_binary(n: u64, u: u64) -> usize {
    debug_assert!(n < u);
    let l = u.ilog2();
    let limit = ((1_u64 << l) << 1).wrapping_sub(u);
    let mut result = l as usize;
    if n >= limit {
        result += 1;
    }
    result
}

/// Returns the minimal binary code of `n` with upper bound `u` as a clean
/// value (no bits set beyond its length) and a length, for a single write in
/// stream order.
///
/// A long codeword is `n + limit` in `l + 1` bits; computing the length from
/// the data replaces a branch on it, which is unpredictable when codewords of
/// both lengths are frequent.
#[inline(always)]
pub(crate) fn minimal_binary_word<E: Endianness>(n: u64, u: u64) -> (u64, usize) {
    debug_assert!(n < u);
    let l = u.ilog2();
    debug_assert!(l < u64::BITS, "the cast below is lossless");
    let l = l as usize;
    let limit = ((1_u64 << l) << 1).wrapping_sub(u);
    let long = n >= limit;
    let len = l + usize::from(long);
    let to_write = if long { n + limit } else { n };
    let value = if E::IS_LITTLE {
        // The last bit of a long code follows its first l bits, so on
        // little-endian streams it is the highest bit of the value.
        let s = u64::from(long);
        (to_write >> s) | ((to_write & s) << l)
    } else {
        to_write
    };
    (value, len)
}

/// Trait for reading minimal binary codes.
pub trait MinimalBinaryRead<E: Endianness>: BitRead<E> {
    /// Reads a minimal binary code with upper bound `u`.
    ///
    /// Whether the codeword has a last bit depends on the data, and this
    /// method tests it with a branch, which is the faster choice when the test
    /// is predictable, for example when almost all values have codewords of
    /// the same length. [`GolombRead::read_golomb_param`] can read the last bit
    /// of a remainder with [`BitRead::read_bit_if`] instead, which is faster
    /// when codewords of both lengths are frequent in no predictable order.
    ///
    /// [`GolombRead::read_golomb_param`]: crate::codes::GolombRead::read_golomb_param
    #[inline(always)]
    fn read_minimal_binary(&mut self, u: u64) -> Result<u64, Self::Error> {
        let l = u.ilog2();
        let mut prefix = self.read_bits(l as _)?;
        let limit = ((1_u64 << l) << 1).wrapping_sub(u);

        Ok(if prefix < limit {
            prefix
        } else {
            prefix <<= 1;
            prefix |= self.read_bits(1)?;
            prefix - limit
        })
    }
}

/// Reads a minimal binary code with upper bound `u`, reading its last bit,
/// if any, with [`BitRead::read_bit_if`].
///
/// Readers such as [`BufBitReader`] implement [`read_bit_if`] without a branch
/// on the data, which pays off when codewords of both lengths are frequent
/// and in no predictable order; on other readers, and when the length is
/// predictable, [`MinimalBinaryRead::read_minimal_binary`] is as fast or
/// faster. In any case, as with [`read_minimal_binary`], no bit past the
/// codeword is consumed.
///
/// [`BufBitReader`]: crate::impls::BufBitReader
/// [`read_bit_if`]: BitRead::read_bit_if
/// [`read_minimal_binary`]: MinimalBinaryRead::read_minimal_binary
#[inline(always)]
pub(crate) fn read_minimal_binary_select<E: Endianness, B: BitRead<E> + ?Sized>(
    backend: &mut B,
    u: u64,
) -> Result<u64, B::Error> {
    let l = u.ilog2();
    let prefix = backend.read_bits(l as _)?;
    let limit = ((1_u64 << l) << 1).wrapping_sub(u);
    let long = prefix >= limit;
    // Zero if the codeword is short, as no bit is read then.
    let bit = backend.read_bit_if(long)?;
    let long = u64::from(long);
    // A long codeword is the l + 1 bits minus limit; a short one is the
    // prefix. Arithmetic rather than a select, so that no build turns it into
    // a branch.
    Ok(((prefix << long) | bit) - (limit & long.wrapping_neg()))
}

/// Trait for writing minimal binary codes.
pub trait MinimalBinaryWrite<E: Endianness>: BitWrite<E> {
    #[inline(always)]
    fn write_minimal_binary(&mut self, n: u64, u: u64) -> Result<usize, Self::Error> {
        debug_assert!(n < u);
        let l = u.ilog2();
        let limit = ((1_u64 << l) << 1).wrapping_sub(u);

        if n < limit {
            self.write_bits(n, l as _)?;
            Ok(l as usize)
        } else {
            let to_write = n + limit;
            self.write_bits(to_write >> 1, l as _)?;
            self.write_bits(to_write & 1, 1)?;
            Ok((l + 1) as usize)
        }
    }
}

impl<E: Endianness, B: BitRead<E>> MinimalBinaryRead<E> for B {}
impl<E: Endianness, B: BitWrite<E>> MinimalBinaryWrite<E> for B {}

#[cfg(test)]
#[cfg(feature = "std")]
mod tests {
    use super::read_minimal_binary_select;
    use crate::prelude::*;

    /// A code that ends exactly at the end of a strict stream decodes, and a
    /// code missing its last bit does not, with both decoders.
    #[test]
    fn test_read_at_end_of_stream() {
        // With u = 5, values 0, 1, and 2 take two bits, 3 and 4 three bits;
        // 32 two-bit codes fill exactly one u64 word.
        macro_rules! check {
            ($E:ty, $reader:ident, $read:expr) => {{
                let mut words = Vec::<u64>::new();
                let mut w = BufBitWriter::<$E, _>::new(MemWordWriterVec::new(&mut words));
                for i in 0..32 {
                    w.write_minimal_binary(i % 3, 5).unwrap();
                }
                drop(w);
                assert_eq!(words.len(), 1);
                let mut r = $reader::<$E, _>::new(MemWordReader::new(&words[..]));
                for i in 0..32 {
                    assert_eq!($read(&mut r, 5).unwrap(), i % 3);
                }

                // The last code is the two-bit prefix of a three-bit code.
                let mut words = Vec::<u64>::new();
                let mut w = BufBitWriter::<$E, _>::new(MemWordWriterVec::new(&mut words));
                for _ in 0..31 {
                    w.write_minimal_binary(0, 5).unwrap();
                }
                w.write_bits(0b11, 2).unwrap();
                drop(w);
                assert_eq!(words.len(), 1);
                let mut r = $reader::<$E, _>::new(MemWordReader::new(&words[..]));
                for _ in 0..31 {
                    assert_eq!($read(&mut r, 5).unwrap(), 0);
                }
                assert!($read(&mut r, 5).is_err());
            }};
        }
        macro_rules! check_both {
            ($E:ty, $reader:ident) => {
                check!($E, $reader, |r: &mut $reader<$E, _>, u| r
                    .read_minimal_binary(u));
                check!($E, $reader, |r: &mut $reader<$E, _>, u| {
                    read_minimal_binary_select(r, u)
                });
            };
        }
        check_both!(BE, BufBitReader);
        check_both!(LE, BufBitReader);
        check_both!(BE, BitReader);
        check_both!(LE, BitReader);
    }

    /// Bounds whose codewords cover every case: no long codewords (powers of
    /// two, including 1), one short codeword, and bounds of 2⁶³ and above, for
    /// which the computation of the limit wraps around.
    fn bounds() -> Vec<u64> {
        let mut bounds: Vec<u64> = (1..=70).collect();
        for k in 7..64 {
            let p = 1_u64 << k;
            bounds.extend([p - 1, p, p + 1, p | (p >> 1)]);
        }
        bounds.push(u64::MAX);
        bounds
    }

    /// Values whose codewords cover both lengths and their boundaries.
    fn values(u: u64) -> Vec<u64> {
        if u <= 70 {
            return (0..u).collect();
        }
        let l = u.ilog2();
        let limit = ((1_u64 << l) << 1).wrapping_sub(u);
        let mut values = vec![0, 1, u / 2, u - 2, u - 1];
        if limit > 0 && limit < u {
            values.extend([limit - 1, limit]);
        }
        values
    }

    /// Both decoders read back what the writer wrote, consuming exactly the
    /// written bits, on every reader and stream endianness.
    #[test]
    fn test_decoders_agree() {
        macro_rules! check {
            ($E:ty, $reader:ident, $W:ty) => {
                for u in bounds() {
                    let values = values(u);
                    let mut words = Vec::<$W>::new();
                    let mut w = BufBitWriter::<$E, _>::new(MemWordWriterVec::new(&mut words));
                    // A two-bit code before each value, so that codewords
                    // start at every offset and straddle word boundaries.
                    for &v in &values {
                        w.write_bits(0b10, 2).unwrap();
                        w.write_minimal_binary(v, u).unwrap();
                    }
                    w.write_bits(0b101, 3).unwrap();
                    drop(w);
                    let mut r1 = $reader::<$E, _>::new(MemWordReader::new_inf(&words[..]));
                    let mut r2 = $reader::<$E, _>::new(MemWordReader::new_inf(&words[..]));
                    for &v in &values {
                        assert_eq!(r1.read_bits(2).unwrap(), 0b10);
                        assert_eq!(r2.read_bits(2).unwrap(), 0b10);
                        assert_eq!(r1.read_minimal_binary(u).unwrap(), v, "u = {u}");
                        assert_eq!(
                            read_minimal_binary_select(&mut r2, u).unwrap(),
                            v,
                            "u = {u}"
                        );
                    }
                    assert_eq!(r1.read_bits(3).unwrap(), 0b101);
                    assert_eq!(r2.read_bits(3).unwrap(), 0b101);
                }
            };
        }
        check!(BE, BufBitReader, u32);
        check!(LE, BufBitReader, u32);
        check!(BE, BufBitReader, u64);
        check!(LE, BufBitReader, u64);
        check!(BE, BitReader, u64);
        check!(LE, BitReader, u64);
    }
}
