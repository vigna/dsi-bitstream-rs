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
    read_minimal_binary_select,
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

/// Returns whether, on the implied distribution of the Golomb code with
/// modulus `b`, [`GolombRead::read_golomb_param`] is faster with
/// `BRANCHLESS` true: the minimal binary codewords of the remainders have both
/// lengths often enough that a test on the length mispredicts often.
///
/// Let *b* = 2*ˡ*(1 + *t*), with *t* in [0 . . 1). The minimal binary code of
/// the remainders has 2*ˡ*⁺¹ − *b* short codewords, of *l* bits, and
/// 2(*b* − 2*ˡ*) long ones, of *l* + 1 bits; on the implied distribution, in
/// which a codeword of length *n* has probability proportional to 2⁻*ⁿ*, the
/// codeword of a remainder is thus long with probability *t*. A test on the
/// length mispredicts more often as *t* moves away from 0 and 1, whereas
/// reading the bit without a branch makes every code a few cycles slower. On
/// a Zen 4 core with a [`BufBitReader`], the second choice was faster for *t*
/// from 3/16 to 7/8 and slower for *t* ≤ 1/8 and *t* ≥ 15/16, so the
/// thresholds are 3/16 and 29/32: powers of two, which have no long
/// codewords, and moduli just above or below them, whose codewords are almost
/// all short or almost all long, keep the test.
///
/// The dispatch code uses this function in const contexts, to choose how to
/// read each modulus it supports at compile time.
///
/// [`BufBitReader`]: crate::impls::BufBitReader
#[must_use]
pub(crate) const fn branchless_remainder(b: u64) -> bool {
    // The six bits of b starting from its leading one, that is, 32 + ⌊32t⌋.
    // A wrapping shift, as there are 64 leading zeros when b = 0.
    let top = b.wrapping_shl(b.leading_zeros()) >> 58;
    // t in [3/16 . . 29/32), that is, ⌊32t⌋ in [6 . . 29).
    top.wrapping_sub(32 + 6) < 29 - 6
}

/// Trait for reading Golomb codes.
pub trait GolombRead<E: Endianness>: BitRead<E> + MinimalBinaryRead<E> {
    /// Reads a Golomb code with modulus `b`.
    ///
    /// This method is [`read_golomb_param`] with `BRANCHLESS` false.
    ///
    /// [`read_golomb_param`]: GolombRead::read_golomb_param
    #[inline(always)]
    fn read_golomb(&mut self, b: u64) -> Result<u64, Self::Error> {
        self.read_golomb_param::<false>(b)
    }

    /// Reads a Golomb code with modulus `b`, choosing how to read the
    /// optional last bit of the minimal binary codeword of the remainder.
    ///
    /// With `BRANCHLESS` false, the remainder is read with
    /// [`MinimalBinaryRead::read_minimal_binary`], which tests the length of
    /// its codeword with a branch: this is the faster choice when the length
    /// is predictable, for example when the modulus is a power of two, or just
    /// above or below one.
    ///
    /// With `BRANCHLESS` true, the last bit is read with
    /// [`BitRead::read_bit_if`], which readers such as [`BufBitReader`]
    /// implement without a branch on the data: this is the faster choice when
    /// codewords of both lengths are frequent in no predictable order, as on
    /// geometric data with most moduli. On a Zen 4 core, with data following
    /// the implied distribution, it was faster for *b* = 2*ˡ*(1 + *t*) with *t*
    /// in [3/16 . . 29/32), such as 3, 5–7, 10–15, and 19–30, and slower for
    /// the other moduli. The [dispatch] code makes this choice at compile time
    /// for the moduli it supports.
    ///
    /// [`BufBitReader`]: crate::impls::BufBitReader
    /// [dispatch]: crate::dispatch
    #[inline(always)]
    fn read_golomb_param<const BRANCHLESS: bool>(&mut self, b: u64) -> Result<u64, Self::Error> {
        Ok(self.read_unary()? * b
            + if BRANCHLESS {
                read_minimal_binary_select(self, b)?
            } else {
                self.read_minimal_binary(b)?
            })
    }
}

/// Returns the first value whose Golomb code with modulus `b` has at least 64
/// bits.
#[inline(always)]
fn first_long(b: u64) -> u64 {
    let l = b.ilog2();
    if l == 63 {
        return 0;
    }
    // In quotient bucket 62 - l only the l-bit suffixes still fit.
    // There are 2^(l+1) - b of them (all b for a power of two).
    u64::from(62 - l) * b + ((2_u64 << l) - b)
}

/// Trait for writing Golomb codes.
pub trait GolombWrite<E: Endianness>: BitWrite<E> + MinimalBinaryWrite<E> {
    /// Writes a Golomb code with modulus `b`.
    ///
    /// This method is [`write_golomb_param`] with `BRANCHLESS` false.
    ///
    /// [`write_golomb_param`]: GolombWrite::write_golomb_param
    #[inline(always)]
    fn write_golomb(&mut self, n: u64, b: u64) -> Result<usize, Self::Error> {
        self.write_golomb_param::<false>(n, b)
    }

    /// Writes a Golomb code with modulus `b`, choosing how to write the
    /// minimal binary codeword of the remainder.
    ///
    /// With `BRANCHLESS` false, the quotient is written with
    /// [`BitWrite::write_unary`] and the remainder with
    /// [`MinimalBinaryWrite::write_minimal_binary`], which tests the length of
    /// its codeword with a branch.
    ///
    /// With `BRANCHLESS` true, the length of the codeword of the remainder is
    /// computed without a branch, and codes shorter than 64 bits are written
    /// with a single call to [`BitWrite::write_bits`]; longer codes are written
    /// as with `BRANCHLESS` false. The arithmetic depends on the modulus, so
    /// this choice pays when the modulus is a constant: on a Zen 4 core, with
    /// a [`BufBitWriter`] and data following the implied distribution, it was
    /// faster for the constant moduli from 2 to 31 that were measured (except
    /// 17 on little-endian streams, 2% slower), and slower for 33 and 257; with
    /// a modulus known only at run time, it was slower for 2 and 4. The
    /// [dispatch] code makes this choice for all the moduli it supports.
    ///
    /// [`BufBitWriter`]: crate::impls::BufBitWriter
    /// [dispatch]: crate::dispatch
    #[inline(always)]
    fn write_golomb_param<const BRANCHLESS: bool>(
        &mut self,
        n: u64,
        b: u64,
    ) -> Result<usize, Self::Error> {
        let q = n / b;
        if BRANCHLESS && n < first_long(b) {
            debug_assert!(q < 63, "the cast below is lossless");
            let (u, u_len) = unary_word::<E>(q as usize);
            let (mb, mb_len) = minimal_binary_word::<E>(n % b, b);
            self.write_bits(concat::<E>(u, u_len, mb, mb_len), u_len + mb_len)?;
            return Ok(u_len + mb_len);
        }
        Ok(self.write_unary(q)? + self.write_minimal_binary(n % b, b)?)
    }
}

impl<E: Endianness, B: BitRead<E>> GolombRead<E> for B {}
impl<E: Endianness, B: BitWrite<E>> GolombWrite<E> for B {}

#[cfg(test)]
#[cfg(feature = "std")]
mod tests {
    use super::{branchless_remainder, first_long, len_golomb};
    use crate::prelude::*;

    /// The moduli for which the dispatch code reads the remainder without a
    /// branch: never powers of two, which have no long codewords.
    #[test]
    fn test_branchless_remainder() {
        for k in 0..64 {
            assert!(!branchless_remainder(1 << k), "b = 2^{k}");
        }
        assert!(!branchless_remainder(u64::MAX));
        let dispatched: Vec<u64> = [3, 5, 6, 7, 9, 10]
            .into_iter()
            .filter(|&b| branchless_remainder(b))
            .collect();
        assert_eq!(dispatched, [3, 5, 6, 7, 10]);
    }

    /// Golomb codes read back, consuming exactly the written bits, whichever
    /// way the remainder is read, and both writes produce the same bits.
    #[test]
    fn test_read_golomb() {
        let mut moduli: Vec<u64> = (1..=300).collect();
        for k in 9..64 {
            let p = 1_u64 << k;
            moduli.extend([
                p - 1,
                p + 1,
                p | (p >> 1),
                p | (p >> 3),
                p | (p >> 1) | (p >> 2),
            ]);
        }
        moduli.push(u64::MAX);
        macro_rules! check {
            ($E:ty, $reader:ident, $W:ty) => {
                for &b in &moduli {
                    // Every remainder for small moduli; otherwise both
                    // lengths and their boundary, with a nonzero quotient.
                    let values: Vec<u64> = if b <= 300 {
                        (0..3 * b).collect()
                    } else {
                        let l = b.ilog2();
                        let limit = ((1_u64 << l) << 1).wrapping_sub(b);
                        let mut values = vec![0, b - 1, limit.saturating_sub(1), limit];
                        if let Some(v) = b.checked_add(limit) {
                            values.push(v);
                        }
                        values.retain(|&v| v / b < 64);
                        values
                    };
                    let mut words = Vec::<$W>::new();
                    let mut w = BufBitWriter::<$E, _>::new(MemWordWriterVec::new(&mut words));
                    for &v in &values {
                        w.write_bits(0b10, 2).unwrap();
                        w.write_golomb(v, b).unwrap();
                    }
                    w.write_bits(0b101, 3).unwrap();
                    drop(w);
                    let mut words_branchless = Vec::<$W>::new();
                    let mut w =
                        BufBitWriter::<$E, _>::new(MemWordWriterVec::new(&mut words_branchless));
                    for &v in &values {
                        w.write_bits(0b10, 2).unwrap();
                        w.write_golomb_param::<true>(v, b).unwrap();
                    }
                    w.write_bits(0b101, 3).unwrap();
                    drop(w);
                    assert_eq!(words_branchless, words, "b = {b}");
                    let mut r1 = $reader::<$E, _>::new(MemWordReader::new_inf(&words[..]));
                    let mut r2 = $reader::<$E, _>::new(MemWordReader::new_inf(&words[..]));
                    for &v in &values {
                        assert_eq!(r1.read_bits(2).unwrap(), 0b10);
                        assert_eq!(r2.read_bits(2).unwrap(), 0b10);
                        assert_eq!(r1.read_golomb(b).unwrap(), v, "b = {b}");
                        assert_eq!(r2.read_golomb_param::<true>(b).unwrap(), v, "b = {b}");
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

    /// `first_long(b)` is the first value whose code has at least 64 bits.
    #[test]
    fn test_first_long() {
        for l in 0..64 {
            let power = 1_u64 << l;
            for b in [power.saturating_sub(1).max(1), power, power + 1, u64::MAX] {
                let n = first_long(b);
                if n > 0 {
                    assert_eq!(len_golomb(n - 1, b), 63);
                }
                assert_eq!(len_golomb(n, b), 64);
            }
        }
        assert_eq!(len_golomb(u64::MAX, 1 << 62), 66);
        assert_eq!(len_golomb(u64::MAX, u64::MAX), 65);
    }
}
