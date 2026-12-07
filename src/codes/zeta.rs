/*
 * SPDX-FileCopyrightText: 2023 Tommaso Fontana
 * SPDX-FileCopyrightText: 2023 Inria
 * SPDX-FileCopyrightText: 2023 Sebastiano Vigna
 *
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 */

//! Boldi–Vigna ζ codes.
//!
//! The ζ code with parameter *k* ≥ 1 of a natural number *n* is the
//! concatenation of the unary code of *h* = ⌊⌊log₂(*n* + 1)⌋ / *k*⌋ and of the
//! [minimal binary code] of *n* + 1 − 2*ʰᵏ* with 2⁽*ʰ* ⁺ ¹⁾*ᵏ* − 2*ʰᵏ* as upper
//! bound.
//!
//! The implied distribution of a ζ code with parameter *k* is ≈ 1/*x*<sup>1 +
//! 1/*k*</sup>.
//!
//! Note that ζ₁ = [π₀] = [γ] and ζ₂ = [π₁]. However, due to [subtle problems
//! with endianness], in the little-endian case ζ₂ and π₁ have the same codeword
//! lengths but slightly permuted bits.
//!
//! This module provides a generic implementation of ζ codes, and a specialized
//! implementation for ζ₃ that may use tables.
//!
//! The supported range is [0 . . 2⁶⁴ – 1) for *k* in [1 . . 64).
//!
//! # References
//!
//! Paolo Boldi and Sebastiano Vigna. “[Codes for the World–Wide Web]”. Internet
//! Math., 2(4):405–427, 2005.
//!
//! [minimal binary code]: crate::codes::minimal_binary
//! [π₀]: crate::codes::pi
//! [γ]: crate::codes::gamma
//! [π₁]: crate::codes::pi
//! [subtle problems with endianness]: crate::codes
//! [Codes for the World–Wide Web]: https://doi.org/10.1080/15427951.2005.10129113

use super::minimal_binary::minimal_binary_word;
use super::{MinimalBinaryWrite, concat, len_minimal_binary, unary_word, zeta_tables};
use crate::traits::*;

/// Returns the length of the ζ code with parameter `k` for `n`.
#[must_use]
#[inline(always)]
#[allow(clippy::collapsible_if)]
pub const fn len_zeta_param<const USE_TABLE: bool>(mut n: u64, k: usize) -> usize {
    debug_assert!(k >= 1);
    if USE_TABLE {
        if k == zeta_tables::K {
            // We cannot use .get() here because n is a u64
            if n < zeta_tables::LEN.len() as u64 {
                return zeta_tables::LEN[n as usize] as usize;
            }
        }
    }
    debug_assert!(n < u64::MAX);
    n += 1;
    let h = n.ilog2() as usize / k;
    let l = 1 << (h * k);
    h + 1 + len_minimal_binary(n - l, (l << k).wrapping_sub(l))
}

/// Returns the length of the ζ code with parameter `k` for `n` using
/// a default value for `USE_TABLE`.
#[must_use]
#[inline(always)]
pub const fn len_zeta(n: u64, k: usize) -> usize {
    len_zeta_param::<true>(n, k)
}

/// Trait for reading ζ codes.
///
/// This is the trait you should usually pull into scope to read ζ codes.
pub trait ZetaRead<E: Endianness>: BitRead<E> {
    fn read_zeta(&mut self, k: usize) -> Result<u64, Self::Error>;
    fn read_zeta3(&mut self) -> Result<u64, Self::Error>;
}

/// Parametric trait for reading ζ codes.
///
/// This trait is more general than [`ZetaRead`], as it makes it possible
/// to specify how to use tables using const parameters.
///
/// We provide an implementation of this trait for [`BitRead`]. An implementation
/// of [`ZetaRead`] using default values is usually provided exploiting the
/// [`crate::codes::params::ReadParams`] mechanism.
pub trait ZetaReadParam<E: Endianness>: BitRead<E> {
    fn read_zeta_param(&mut self, k: usize) -> Result<u64, Self::Error>;
    fn read_zeta3_param<const USE_TABLE: bool>(&mut self) -> Result<u64, Self::Error>;
}

impl<B: BitRead<BE>> ZetaReadParam<BE> for B {
    #[inline(always)]
    fn read_zeta_param(&mut self, k: usize) -> Result<u64, B::Error> {
        default_read_zeta(self, k)
    }

    #[inline(always)]
    fn read_zeta3_param<const USE_TABLE: bool>(&mut self) -> Result<u64, B::Error> {
        const {
            if USE_TABLE {
                zeta_tables::check_read_table(B::PEEK_BITS)
            }
        }
        if USE_TABLE {
            if let Some((res, _)) = zeta_tables::read_table_be(self) {
                return Ok(res);
            }
        }
        default_read_zeta(self, 3)
    }
}

impl<B: BitRead<LE>> ZetaReadParam<LE> for B {
    #[inline(always)]
    fn read_zeta_param(&mut self, k: usize) -> Result<u64, B::Error> {
        default_read_zeta(self, k)
    }

    #[inline(always)]
    fn read_zeta3_param<const USE_TABLE: bool>(&mut self) -> Result<u64, B::Error> {
        const {
            if USE_TABLE {
                zeta_tables::check_read_table(B::PEEK_BITS)
            }
        }
        if USE_TABLE {
            if let Some((res, _)) = zeta_tables::read_table_le(self) {
                return Ok(res);
            }
        }
        default_read_zeta(self, 3)
    }
}

/// Marks the branch calling it as unlikely.
#[cold]
#[inline]
fn cold() {}

/// Default, internal non-table based implementation that works
/// for any endianness.
///
/// The minimal binary code is decoded here, rather than by calling
/// [`read_minimal_binary`], because in a ζ code its parameters are known:
/// after the unary code of *h*, the first 2*ʰᵏ* codewords have *hk* + *k* − 1
/// bits, and the remaining ones have one more bit.
///
/// [`read_minimal_binary`]: super::MinimalBinaryRead::read_minimal_binary
#[inline(always)]
fn default_read_zeta<BO: Endianness, B: BitRead<BO>>(
    backend: &mut B,
    k: usize,
) -> Result<u64, B::Error> {
    debug_assert!(k >= 1);
    let h = backend.read_unary()? as usize;
    debug_assert!(h * k < 64);
    let l = 1_u64 << (h * k);
    let mut width = h * k + k - 1;
    // The last interval is cut at 2⁶⁴, and its shorter codewords have 63
    // bits. A minimum would compile to a conditional move that delays the
    // read of every codeword; this test is almost never true, so it is
    // predicted, and it delays nothing
    if width > 63 {
        cold();
        width = 63;
    }
    let prefix = backend.read_bits(width)?;
    // Whether the codeword has one more bit depends on the data, so a test
    // would be unpredictable: we read zero or one bits instead
    let extra = (prefix >= l) as usize;
    let bit = backend.read_bits(extra)?;
    // A shorter codeword is the offset from l, so we add l; a longer
    // codeword is the offset plus l already, so we add zero
    Ok(((prefix << extra) | bit) + (l & (extra as u64).wrapping_sub(1)) - 1)
}

/// Trait for writing ζ codes.
///
/// This is the trait you should usually pull into scope to write ζ codes.
pub trait ZetaWrite<E: Endianness>: BitWrite<E> {
    fn write_zeta(&mut self, n: u64, k: usize) -> Result<usize, Self::Error>;
    fn write_zeta3(&mut self, n: u64) -> Result<usize, Self::Error>;
}

/// Parametric trait for writing ζ codes.
///
/// This trait is more general than [`ZetaWrite`], as it makes it possible
/// to specify how to use tables using const parameters.
///
/// We provide an implementation of this trait for [`BitWrite`]. An implementation
/// of [`ZetaWrite`] using default values is usually provided exploiting the
/// [`crate::codes::params::WriteParams`] mechanism.
pub trait ZetaWriteParam<E: Endianness>: BitWrite<E> {
    fn write_zeta_param(&mut self, n: u64, k: usize) -> Result<usize, Self::Error>;
    fn write_zeta3_param<const USE_TABLE: bool>(&mut self, n: u64) -> Result<usize, Self::Error>;
}

impl<B: BitWrite<BE>> ZetaWriteParam<BE> for B {
    #[inline(always)]
    fn write_zeta_param(&mut self, n: u64, k: usize) -> Result<usize, Self::Error> {
        default_write_zeta(self, n, k)
    }

    #[inline(always)]
    #[allow(clippy::collapsible_if)]
    fn write_zeta3_param<const USE_TABLE: bool>(&mut self, n: u64) -> Result<usize, Self::Error> {
        if USE_TABLE {
            if let Some(len) = zeta_tables::write_table_be(self, n)? {
                return Ok(len);
            }
        }
        default_write_zeta(self, n, 3)
    }
}

impl<B: BitWrite<LE>> ZetaWriteParam<LE> for B {
    #[inline(always)]
    fn write_zeta_param(&mut self, n: u64, k: usize) -> Result<usize, Self::Error> {
        default_write_zeta(self, n, k)
    }

    #[inline(always)]
    #[allow(clippy::collapsible_if)]
    fn write_zeta3_param<const USE_TABLE: bool>(&mut self, n: u64) -> Result<usize, Self::Error> {
        if USE_TABLE {
            if let Some(len) = zeta_tables::write_table_le(self, n)? {
                return Ok(len);
            }
        }
        default_write_zeta(self, n, 3)
    }
}

/// The first value whose ζ code with parameter `k` has at least 64 bits, for
/// `k` in [1 . . 64).
///
/// The limits are computed at compile time, rather than for each write.
const FIRST_LONG: [u64; 64] = {
    let mut limits = [0; 64];
    let mut k = 1;
    while k < 64 {
        let mut n = 0;
        while len_zeta_param::<false>(n, k) < 64 {
            n = (n << 1) | 1;
        }
        limits[k] = n;
        k += 1;
    }
    limits
};

/// Default, internal non-table based implementation that works
/// for any endianness.
///
/// Codes shorter than 64 bits are written with a single call to
/// [`BitWrite::write_bits`]; longer codes with a unary code and a minimal
/// binary code, as before.
#[inline(always)]
fn default_write_zeta<E: Endianness, B: BitWrite<E>>(
    backend: &mut B,
    mut n: u64,
    k: usize,
) -> Result<usize, B::Error> {
    debug_assert!(k >= 1);
    debug_assert!(n < u64::MAX);
    let fits = n < FIRST_LONG[k];
    n += 1;
    let h = n.ilog2() as usize / k;
    let l = 1 << (h * k);

    debug_assert!(l <= n, "{} <= {}", l, n);

    let bound = (l << k).wrapping_sub(l);
    if fits {
        let (mb, mb_len) = minimal_binary_word::<E>(n - l, bound);
        let (u, u_len) = unary_word::<E>(h);
        backend.write_bits(concat::<E>(u, u_len, mb, mb_len), u_len + mb_len)?;
        return Ok(u_len + mb_len);
    }

    Ok(backend.write_unary(h as u64)? + backend.write_minimal_binary(n - l, bound)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `FIRST_LONG[k]` is the first value whose code has at least 64 bits.
    #[test]
    fn test_first_long() {
        for (k, n) in FIRST_LONG.into_iter().enumerate().skip(1) {
            assert!(len_zeta_param::<false>(n - 1, k) < 64);
            assert!(len_zeta_param::<false>(n, k) >= 64);
            let h = 63 / k;
            // The final truncated group has 64-bit suffixes unless its
            // lower bound is 2^63, in which case every suffix has 63 bits.
            assert_eq!(
                len_zeta_param::<false>(u64::MAX - 1, k),
                h + 65 - usize::from(h * k == 63)
            );
        }
    }
}
