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

/// Trait for reading minimal binary codes.
pub trait MinimalBinaryRead<E: Endianness>: BitRead<E> {
    #[inline(always)]
    fn read_minimal_binary(&mut self, u: u64) -> Result<u64, Self::Error> {
        let l = u.ilog2();
        let prefix = self.read_bits(l as _)?;
        let limit = ((1_u64 << l) << 1).wrapping_sub(u);
        // With u a power of two no code has a further bit; the test depends
        // only on the parameter, so it is predictable.
        if u.is_power_of_two() {
            return Ok(prefix);
        }

        // Whether the code has one more bit depends on the data, so a branch
        // on it mispredicts often (on half of the codes for Golomb codes with
        // b = 3): we read zero or one bits instead, and select the value.
        // Reading zero bits never touches the backend, so, as with a branch,
        // nothing past the code is read.
        let long = prefix >= limit;
        let bit = self.read_bits(usize::from(long))?;
        Ok(if long {
            ((prefix << 1) | bit) - limit
        } else {
            prefix
        })
    }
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
    use crate::prelude::*;

    /// A code that ends exactly at the end of a strict stream decodes, and a
    /// code missing its last bit does not.
    #[test]
    fn test_read_at_end_of_stream() {
        // With u = 5, values 0, 1, and 2 take two bits, 3 and 4 three bits;
        // 32 two-bit codes fill exactly one u64 word.
        macro_rules! check {
            ($E:ty, $reader:ident) => {{
                let mut words = Vec::<u64>::new();
                let mut w = BufBitWriter::<$E, _>::new(MemWordWriterVec::new(&mut words));
                for i in 0..32 {
                    w.write_minimal_binary(i % 3, 5).unwrap();
                }
                drop(w);
                assert_eq!(words.len(), 1);
                let mut r = $reader::<$E, _>::new(MemWordReader::new(&words[..]));
                for i in 0..32 {
                    assert_eq!(r.read_minimal_binary(5).unwrap(), i % 3);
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
                    assert_eq!(r.read_minimal_binary(5).unwrap(), 0);
                }
                assert!(r.read_minimal_binary(5).is_err());
            }};
        }
        check!(BE, BufBitReader);
        check!(LE, BufBitReader);
        check!(BE, BitReader);
        check!(LE, BitReader);
    }
}
