/*
 * SPDX-FileCopyrightText: 2023 Sebastiano Vigna
 *
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 */

//! Golomb codes.
//!
//! Given a modulus *b* ≥ 1, the Golomb code of a natural number *x* is given by
//! ⌊*x* / *b*⌋ in [unary code] followed by the [minimal binary code] of *x* mod
//! *b*.
//!
//! Let *r* be the root of order *b* of 2: then, the implied distribution of the
//! Golomb code with modulus *b* is ≈ 1/*rˣ*.
//!
//! Note that the Golomb code for *b* = 1 is exactly the unary code.
//!
//! For natural numbers distributed with a geometric distribution with base *p*,
//! the optimal code is a Golomb code with [*b* = ⌈−log(2 − *p*) / log(1 −
//! *p*)⌉].
//!
//! For a faster, less precise alternative, see [Rice codes].
//!
//! The supported range is [0 . . 2⁶⁴) for *b* in [1 . . 2⁶⁴), but writing
//! 2⁶⁴ – 1 when *b* = 1 requires writing the unary code for 2⁶⁴ – 1, which
//! might not be possible depending on the [`BitWrite`]
//! implementation (and would require writing 2⁶⁴ bits anyway).
//!
//! # References
//!
//! Solomon W. Golomb, “[Run-length encodings (Corresp.)]”. IEEE Transactions on
//! Information Theory, 12(3):399–401, July 1966.
//!
//! Robert G. Gallager and David C. Van Voorhis, “[Optimal source codes for
//! geometrically distributed integer alphabets (Corresp.)]”. IEEE Transactions
//! on Information Theory, 21(2):228–230, March 1975.
//!
//! [unary code]: BitRead::read_unary
//! [minimal binary code]: super::minimal_binary
//! [*b* = ⌈−log(2 − *p*) / log(1 − *p*)⌉]: b
//! [Rice codes]: super::rice
//! [Run-length encodings (Corresp.)]: https://doi.org/10.1109/TIT.1966.1053907
//! [Optimal source codes for geometrically distributed integer alphabets (Corresp.)]: https://doi.org/10.1109/TIT.1975.1055357

use super::minimal_binary::{
    MinimalBinaryRead, MinimalBinaryWrite, len_minimal_binary, minimal_binary_word,
};
use super::{concat, unary_word};
use crate::traits::*;

/// Returns the length of the Golomb code for `n` with modulus `b`.
#[must_use]
#[inline(always)]
pub const fn len_golomb(n: u64, b: u64) -> usize {
    (n / b) as usize + 1 + len_minimal_binary(n % b, b)
}

/// Returns the optimal value of *b* for a geometric distribution of base *p*,
/// that is, ⌈−log(2 − *p*) / log(1 − *p*)⌉.
#[must_use]
#[cfg(feature = "std")]
pub fn b(p: f64) -> u64 {
    (-(2.0 - p).ln() / (1.0 - p).ln()).ceil() as u64
}

/// Trait for reading Golomb codes.
pub trait GolombRead<E: Endianness>: BitRead<E> + MinimalBinaryRead<E> {
    #[inline(always)]
    fn read_golomb(&mut self, b: u64) -> Result<u64, Self::Error> {
        Ok(self.read_unary()? * b + self.read_minimal_binary(b)?)
    }
}

/// Trait for writing Golomb codes.
pub trait GolombWrite<E: Endianness>: BitWrite<E> + MinimalBinaryWrite<E> {
    #[inline(always)]
    fn write_golomb(&mut self, n: u64, b: u64) -> Result<usize, Self::Error> {
        let (mb, mb_len) = minimal_binary_word::<E>(n % b, b);
        if let Ok(q) = usize::try_from(n / b) {
            if q < 63_usize.saturating_sub(mb_len) {
                // The whole code fits in a single write.
                let (u, u_len) = unary_word::<E>(q);
                self.write_bits(concat::<E>(u, u_len, mb, mb_len), u_len + mb_len)?;
                return Ok(u_len + mb_len);
            }
        }
        Ok(self.write_unary(n / b)? + self.write_bits(mb, mb_len)?)
    }
}

impl<E: Endianness, B: BitRead<E>> GolombRead<E> for B {}
impl<E: Endianness, B: BitWrite<E>> GolombWrite<E> for B {}
