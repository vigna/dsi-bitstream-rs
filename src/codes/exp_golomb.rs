/*
 * SPDX-FileCopyrightText: 2023 Sebastiano Vigna
 *
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 */

//! Exponential Golomb codes.
//!
//! Exponential Golomb codes are a variant of Golomb codes with power-of-two
//! modulus (i.e., [Rice codes]) in which the prefix is written using [Elias γ
//! code] instead of unary code. More precisely, the exponential Golomb code
//! with parameter *k* ≥ 0 of a natural number *x* is given by ⌊*x* / 2*ᵏ*⌋ in
//! [γ code] followed by *x* mod 2*ᵏ* in binary *k*-bit representation.
//!
//! The implied distribution of an exponential Golomb code with parameter *k* is
//! ≈ 2²*ᵏ*/2*x*².
//!
//! Note that the exponential Golomb code for *k* = 0 is exactly the [γ code].
//!
//! The supported range is [0 . . 2⁶⁴ – 1) for *k* = 0 and [0 . . 2⁶⁴) for *k*
//! in [1 . . 64).
//!
//! Exponential Golomb codes are used in the [H.264 (MPEG-4)] and [H.265]
//! standards.
//!
//! [Rice codes]: super::rice
//! [Elias γ code]: super::gamma
//! [γ code]: super::gamma
//! [H.264 (MPEG-4)]: https://en.wikipedia.org/wiki/Advanced_Video_Coding
//! [H.265]: https://en.wikipedia.org/wiki/High_Efficiency_Video_Coding

use super::gamma::{GammaRead, GammaWrite, len_gamma};
use crate::traits::*;

/// Returns the length of the exponential Golomb code for `n` with parameter `k`.
#[must_use]
#[inline(always)]
pub const fn len_exp_golomb(n: u64, k: usize) -> usize {
    debug_assert!(k < 64);
    len_gamma(n >> k) + k
}

/// Trait for reading exponential Golomb codes.
pub trait ExpGolombRead<E: Endianness>: GammaRead<E> {
    #[inline(always)]
    fn read_exp_golomb(&mut self, k: usize) -> Result<u64, Self::Error> {
        debug_assert!(k < 64);
        let quotient = self.read_gamma()?;
        debug_assert!(
            quotient <= u64::MAX >> k,
            "malformed exponential Golomb code: value exceeds u64::MAX"
        );
        Ok((quotient << k) + self.read_bits(k)?)
    }
}

/// Trait for writing exponential Golomb codes.
pub trait ExpGolombWrite<E: Endianness>: GammaWrite<E> {
    #[inline(always)]
    fn write_exp_golomb(&mut self, n: u64, k: usize) -> Result<usize, Self::Error> {
        debug_assert!(k < 64);
        let mut written_bits = self.write_gamma(n >> k)?;
        #[cfg(feature = "checks")]
        {
            // Clean up n in case checks are enabled
            let n = n & (1_u128 << k).wrapping_sub(1) as u64;
            written_bits += self.write_bits(n, k)?;
        }
        #[cfg(not(feature = "checks"))]
        {
            written_bits += self.write_bits(n, k)?;
        }
        Ok(written_bits)
    }
}

impl<E: Endianness, B: GammaRead<E>> ExpGolombRead<E> for B {}
impl<E: Endianness, B: GammaWrite<E>> ExpGolombWrite<E> for B {}

#[cfg(all(test, debug_assertions))]
mod tests {
    use crate::prelude::*;

    #[test]
    #[should_panic(expected = "malformed exponential Golomb code: value exceeds u64::MAX")]
    fn test_exp_golomb_oversized_quotient() {
        // Gamma 2 (011), followed by a 63-bit zero remainder.
        let data = [(3_u64 << 61).to_be(), 0];
        let mut reader = <BufBitReader<BE, _>>::new(MemWordReader::new(&data));
        let _ = reader.read_exp_golomb(63);
    }
}
