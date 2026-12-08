/*
 * SPDX-FileCopyrightText: 2023 Tommaso Fontana
 * SPDX-FileCopyrightText: 2023 Inria
 * SPDX-FileCopyrightText: 2023 Sebastiano Vigna
 *
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 */

//! Traits for reading and writing instantaneous codes.
//!
//! This module contains code for reading and writing instantaneous codes.
//! Codewords are uniformly indexed from 0 for all codes. For example, the first
//! few words of [unary], [γ], and [δ] codes are:
//!
//! | Arg |  unary   |    γ    |     δ    |
//! |-----|---------:|--------:|---------:|
//! | 0   |        1 |       1 |        1 |
//! | 1   |       01 |     010 |     0100 |
//! | 2   |      001 |     011 |     0101 |
//! | 3   |     0001 |   00100 |    01100 |
//! | 4   |    00001 |   00101 |    01101 |
//! | 5   |   000001 |   00110 |    01110 |
//! | 6   |  0000001 |   00111 |    01111 |
//! | 7   | 00000001 | 0001000 | 00100000 |
//!
//! If you need to encode signed integers, please use the [`ToInt`] and
//! [`ToNat`] traits, which provide a bijection between signed integers and
//! natural numbers.
//!
//! Each code is implemented as a pair of traits for reading and writing (e.g.,
//! [`GammaReadParam`] and [`GammaWriteParam`]). The traits for reading depend
//! on [`BitRead`], whereas the traits for writing depend on [`BitWrite`]. Note
//! that most codes cannot write the number [`u64::MAX`] because of overflow
//! issues, which could be avoided with tests, but at the price of a significant
//! performance drop.
//!
//! The traits ending with `Param` make it possible to specify parameters—for
//! example, whether to use decoding tables. Usually, one would instead pull
//! into scope non-parametric traits such as [`GammaRead`] and [`GammaWrite`],
//! for which defaults are provided using the mechanism described in the
//! [`params`] module.
//!
//! # Decoding untrusted input
//!
//! For performance, the decoders assume a well-formed stream produced by the
//! corresponding encoder: some derived codeword lengths are guarded only by a
//! `debug_assert!`, and other reachable arithmetic (shifts, `quotient * b`) is
//! unchecked. A malformed or adversarial bit stream (for example one read
//! through [`BufBitReader`] over an untrusted source) may therefore panic or
//! return an incorrect value, depending on the code and on the
//! `debug-assertions`/`overflow-checks` settings, instead of returning an
//! error. The [VByte] decoders additionally check, in debug builds only, that a
//! code terminates within the maximum length of a `u64` code and that its value
//! fits a `u64`. Validate untrusted input, or restrict decoding to a trusted
//! producer, before use; the [`Codes`] descriptor is itself validated when
//! parsed or deserialized.
//!
//! # Big-endian vs. little-endian
//!
//! As discussed in the [traits module], in general reversing the bits of a
//! big-endian bit stream will not yield a little-endian bit stream containing
//! the same sequence of fixed-width integers. The same is true for codes,
//! albeit the situation is more complex.
//!
//! The only code that can be safely reversed is the unary code. All other codes
//! contain some value, and that value is written without reversing its bits.
//! Thus, reversing the bits of a big-endian bit stream containing a sequence of
//! instantaneous codes will not yield a little-endian bit stream containing the
//! same sequence of codes (again, with the exception of unary codes).
//! Technically, the codes written for the little-endian case are different from
//! those written for the big-endian case.
//!
//! For example, the [γ code] of 4 is `00101` in big-endian order, but it is
//! `01100` in little-endian order, so that upon reading the unary code for 2 we
//! can read the `01` part without a bit reversal.
//!
//! The case of [minimal binary codes] is even more convoluted: for example, the
//! code with upper bound 7 has codewords `00`, `010`, `011`, `100`, `101`,
//! `110`, and `111`. To decode such a code without peeking at more bits than
//! necessary, one first reads two bits, and then decides, based on their value,
//! whether to read a further bit and add it on the right. But this means that
//! we have to encode 2 as `011` in the big-endian case, and as `101` in the
//! little-endian case, because we need to read the first two bits to decide
//! whether to read the third one.
//!
//! In some cases, we resort to completely *ad hoc* solutions: for example, in
//! the case of the [ω code], for the little-endian case instead of reversing
//! the bits written at each recursive call (which in principle would be
//! necessary), we simply rotate them to the left by one position, exposing the
//! most significant bit as first bit. This is sufficient to make the decoding
//! possible, and the rotation is a much faster operation than bit reversal.
//!
//! # Dispatch
//!
//! The basic method for accessing codes is through traits like [`GammaRead`]
//! and [`GammaWrite`]. This approach, however, forces a choice of code in the
//! source. To pass a choice of code dynamically, please have a look at the
//! [`dispatch`] module.
//!
//! [unary]: crate::traits::BitRead::read_unary
//! [γ]: gamma
//! [δ]: delta
//! [`GammaReadParam`]: gamma::GammaReadParam
//! [`GammaWriteParam`]: gamma::GammaWriteParam
//! [`BitRead`]: crate::traits::BitRead
//! [`BitWrite`]: crate::traits::BitWrite
//! [`BufBitReader`]: crate::impls::BufBitReader
//! [VByte]: vbyte
//! [`Codes`]: crate::dispatch::Codes
//! [traits module]: crate::traits
//! [γ code]: gamma
//! [minimal binary codes]: minimal_binary
//! [ω code]: omega
//! [`dispatch`]: crate::dispatch

use crate::traits::Endianness;
use num_primitive::{PrimitiveNumberAs, PrimitiveSigned, PrimitiveUnsigned};

/// Concatenates two codewords in stream order, `first` before `second`, each
/// given as a clean value (no bits set beyond its length) and a length, into
/// the value of a single write of `first_len + second_len < 64` bits.
#[inline(always)]
pub(crate) fn concat<E: Endianness>(
    first: u64,
    first_len: usize,
    second: u64,
    second_len: usize,
) -> u64 {
    debug_assert!(first_len + second_len < 64);
    if E::IS_LITTLE {
        first | (second << first_len)
    } else {
        (first << second_len) | second
    }
}

/// Returns the unary code of `n < 63` as a clean value and a length.
#[inline(always)]
pub(crate) fn unary_word<E: Endianness>(n: usize) -> (u64, usize) {
    debug_assert!(n < 63);
    (if E::IS_LITTLE { 1 << n } else { 1 }, n + 1)
}

pub mod params;

pub mod gamma;
pub use gamma::{GammaRead, GammaWrite, len_gamma};

pub mod delta;
pub use delta::{DeltaRead, DeltaWrite, len_delta};

pub mod omega;
pub use omega::{OmegaRead, OmegaWrite, len_omega};

pub mod minimal_binary;
pub use minimal_binary::{MinimalBinaryRead, MinimalBinaryWrite, len_minimal_binary};

pub mod zeta;
pub use zeta::{ZetaRead, ZetaWrite, len_zeta};

pub mod pi;
pub use pi::{PiRead, PiWrite, len_pi};

pub mod golomb;
pub use golomb::{GolombRead, GolombWrite, len_golomb};

pub mod rice;
pub use rice::{RiceRead, RiceWrite, len_rice};

pub mod exp_golomb;
pub use exp_golomb::{ExpGolombRead, ExpGolombWrite, len_exp_golomb};

pub mod vbyte;
pub use vbyte::{
    VByteBeRead, VByteBeWrite, VByteLeRead, VByteLeWrite, bit_len_vbyte, byte_len_vbyte,
};
#[cfg(feature = "std")]
pub use vbyte::{
    vbyte_read, vbyte_read_be, vbyte_read_le, vbyte_write, vbyte_write_be, vbyte_write_le,
};

pub mod delta_tables;
pub mod gamma_tables;
pub mod omega_tables;
pub mod pi_tables;
pub mod zeta_tables;

/// Extension trait mapping natural numbers bijectively to integers.
///
/// The method [`to_int`] will map a natural number `x` to `x / 2` if `x` is
/// even, and to `−(x + 1) / 2` if `x` is odd. The inverse transformation is
/// provided by the [`ToNat`] trait.
///
/// This pair of bijections makes it possible to use instantaneous codes for
/// signed integers by mapping them to natural numbers and back.
///
/// This bijection is best known as the “ZigZag” transformation in Google's
/// [Protocol Buffers], albeit it has been used by [WebGraph] since 2003, and
/// most likely in other software, for the same purpose. Note that the
/// compression standards H.264/H.265 use a different transformation for
/// exponential Golomb codes, mapping a positive integer `x` to `2x − 1` and a
/// zero or negative integer `x` to `−2x`.
///
/// The implementation uses a blanket implementation for all primitive
/// unsigned integer types.
///
/// [`to_int`]: #method.to_int
/// [Protocol Buffers]: https://protobuf.dev/
/// [WebGraph]: http://webgraph.di.unimi.it/
pub trait ToInt {
    type Signed;
    #[must_use]
    fn to_int(self) -> Self::Signed;
}

impl<U: PrimitiveUnsigned + PrimitiveNumberAs<U::Signed>> ToInt for U
where
    U::Signed: PrimitiveSigned,
{
    type Signed = U::Signed;
    #[inline]
    fn to_int(self) -> U::Signed {
        (self >> 1u32).as_to::<U::Signed>() ^ -((self & U::from(1u8)).as_to::<U::Signed>())
    }
}

/// Extension trait mapping signed integers bijectively to natural numbers.
///
/// The method [`to_nat`] will map a nonnegative integer `x` to `2x` and a
/// negative integer `x` to `−2x − 1`. The inverse transformation is provided by
/// the [`ToInt`] trait.
///
/// This pair of bijections makes it possible to use instantaneous codes
/// for signed integers by mapping them to natural numbers and back.
///
/// This bijection is best known as the “ZigZag” transformation in Google's
/// [Protocol Buffers], albeit it has been used by [WebGraph] since 2003, and
/// most likely in other software, for the same purpose. Note that the
/// compression standards H.264/H.265 use a different transformation for
/// exponential Golomb codes, mapping a positive integer `x` to `2x − 1` and a
/// zero or negative integer `x` to `−2x`.
///
/// The implementation uses a blanket implementation for all primitive
/// signed integer types.
///
/// [`to_nat`]: #method.to_nat
/// [Protocol Buffers]: https://protobuf.dev/
/// [WebGraph]: http://webgraph.di.unimi.it/
pub trait ToNat {
    type Unsigned;
    #[must_use]
    fn to_nat(self) -> Self::Unsigned;
}

impl<S: PrimitiveSigned + PrimitiveNumberAs<S::Unsigned>> ToNat for S
where
    S::Unsigned: PrimitiveUnsigned,
{
    type Unsigned = S::Unsigned;
    #[inline]
    fn to_nat(self) -> S::Unsigned {
        (self << 1u32).as_to::<S::Unsigned>() ^ (self >> (S::BITS - 1)).as_to::<S::Unsigned>()
    }
}
