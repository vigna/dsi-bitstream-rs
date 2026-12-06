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
/// value and a length, for a single write in stream order.
///
/// Long codes are `n + limit` in `l + 1` bits: computing the length from the
/// data replaces a branch on it, which is unpredictable.
#[inline(always)]
pub(crate) fn minimal_binary_word<E: Endianness>(n: u64, u: u64) -> (u64, usize) {
    debug_assert!(n < u);
    // Lossless: the binary logarithm of a u64 is less than 64.
    let l = u.ilog2() as usize;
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

/// Trait for writing minimal binary codes.
pub trait MinimalBinaryWrite<E: Endianness>: BitWrite<E> {
    #[inline(always)]
    fn write_minimal_binary(&mut self, n: u64, u: u64) -> Result<usize, Self::Error> {
        let (value, len) = minimal_binary_word::<E>(n, u);
        self.write_bits(value, len)?;
        Ok(len)
    }
}

impl<E: Endianness, B: BitRead<E>> MinimalBinaryRead<E> for B {}
impl<E: Endianness, B: BitWrite<E>> MinimalBinaryWrite<E> for B {}
