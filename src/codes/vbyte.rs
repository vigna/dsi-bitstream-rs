/*
 * SPDX-FileCopyrightText: 2023 Tommaso Fontana
 * SPDX-FileCopyrightText: 2023 Sebastiano Vigna
 *
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 */

//! Variable-length byte codes.
//!
//! These codes represent a natural number as a sequence of bytes, the length of
//! the sequence depends on the magnitude of the number. They are used in many
//! contexts, and they are known under a plethora of different names such as
//! “vbyte”, “varint”, “[variable-length quantity]”, “LEB”, and so on.
//!
//! There are several variants of their definition, but their implied
//! distribution is always ≈ 1/*x*<sup>8/7</sup>
//!
//! The supported range is [0 . . 2⁶⁴).
//!
//! # Definition
//!
//! Since there are a few slightly different variants used in production code
//! and in the literature, before going into the details of this implementation
//! we will try to define a clear taxonomy by explaining in detail the
//! three properties that define such variants.
//!
//! The simplest variable-length byte code encodes a number with a binary
//! representation of *k* bits using ⌈*k* / 7⌉ bytes. The binary representation
//! is left-padded with zeros so to obtain exactly ⌈*k* / 7⌉ blocks of 7 bits.
//! Each block is stored in a byte, prefixed with a continuation bit which is
//! one for all blocks except for the last one.
//!
//! ## Endianness
//!
//! The first property is the endianness of the bytes: in big-endian codes, the
//! first byte contains the highest (most significant) bits, whereas in
//! little-endian codes, the first byte contains the lowest (least significant)
//! bits.
//!
//! In the big-endian variant the first byte holds the most significant bits.
//! Note that the *complete* codes implemented here (which drop the redundant
//! encodings) are not lexicographic across code-length boundaries: for example
//! 16511 encodes to `[0xff, 0x7f]`, but the larger 16512 encodes to
//! `[0x80, 0x80, 0x00]`, which compares byte-wise smaller.
//!
//! ## Completeness
//!
//! This basic representation discussed above is not *complete*, as there are
//! sequences that are not used. For example, zero can be written in many ways
//! (e.g., `0x00` or `0x80 0x00`), but we are using only the single-byte
//! representation. Incompleteness leads to a (small) loss in compression.
//!
//! To have completeness, one can offset the representation in *k* bits by the
//! maximum number representable using *k* − 1 bits. That is, we represent the
//! interval [0 . . 2⁷) with one byte, then the interval [2⁷ . . 2⁷ + 2¹⁴) with two
//! bytes, the interval [2⁷ + 2¹⁴ . . 2⁷ + 2¹⁴ + 2²¹) with three bytes, and so on.
//!
//! ## Grouping
//!
//! In the basic representation, the continuation bit is the most significant
//! bit of each byte. However, one can gather all continuation bits in the first
//! byte ([as UTF-8 does]). This approach makes it possible to compute the
//! length of the code using a call to [`u8::leading_ones`] on the first negated
//! byte, which usually maps to a negation and a call to a fast instruction for
//! the detection of the most significant bit, improving branch prediction.
//!
//! Note that if the code is grouped, choosing a code with the same endianness
//! as your hardware can lead to a performance improvement, as after the first
//! byte the rest of the code can be read with a [`read_exact`].
//!
//! ## Sign
//!
//! It is possible to extend the codes to represent signed integers. Two
//! possible approaches are using a [bijective mapping] between the integers and
//! the natural numbers, or defining a specialized code.
//!
//! # Implementations
//!
//! We provide two unsigned, ungrouped, complete representations, one
//! [big-endian] and one [little-endian]. We recommend in general the big-endian
//! version as it is lexicographical. However, the big-endian version needs a
//! small buffer when writing, so on some hardware the little-endian version
//! might be faster.
//!
//! Note that the endianness of the code is independent from the endianness of
//! the underlying bit stream, as it just depends on the order in which bytes are
//! written.
//!
//! We also provide an unsigned, [grouped], complete representation with the same
//! code lengths. Its continuation information is a unary code, so it is decoded
//! with a unary code and a fixed-width read, rather than with a loop on the
//! bytes of the code whose exit is hard to predict. Its byte order follows the
//! endianness of the bit stream.
//!
//! Since the ungrouped codes are byte-aligned, we provide also convenient, fast
//! methods [`vbyte_write`] and [`vbyte_read`] for them that can be used on
//! types implementing [`std::io::Read`] and [`std::io::Write`]. There are also
//! endianness-specific methods [`vbyte_write_be`], [`vbyte_write_le`],
//! [`vbyte_read_be`], and [`vbyte_read_le`].
//!
//! # Examples
//!
//! - The [LEB128] code used by LLVM is a little-endian incomplete ungrouped
//!   representation. There is both a signed and an unsigned version; the signed
//!   version represents negative numbers using two's complement.
//!
//! - The [code used by git] is a big-endian complete ungrouped representation.
//!
//! - [This implementation in folly] is a little-endian incomplete ungrouped
//!   representation.
//!
//! [variable-length quantity]: https://en.wikipedia.org/wiki/Variable-length_quantity
//! [as UTF-8 does]: https://en.wikipedia.org/wiki/UTF-8
//! [`read_exact`]: std::io::Read::read_exact
//! [bijective mapping]: crate::codes::ToInt
//! [big-endian]: VByteBeRead
//! [little-endian]: VByteLeRead
//! [grouped]: VByteGroupedWrite
//! [LEB128]: https://en.wikipedia.org/wiki/LEB128
//! [code used by git]: https://github.com/git/git/blob/7fb6aefd2aaffe66e614f7f7b83e5b7ab16d4806/varint.c
//! [This implementation in folly]: https://github.com/facebook/folly/blob/dd4a5eb057afbc3c7c7da71801df2ee3c61c47d1/folly/Varint.h#L109

use crate::traits::*;

/// Returns the length of the variable-length byte code for `n` in bytes.
#[must_use]
#[inline(always)]
pub const fn byte_len_vbyte(mut n: u64) -> usize {
    let mut len = 1;
    loop {
        n >>= 7;
        if n == 0 {
            return len;
        }
        n -= 1;
        len += 1;
    }
}

/// Returns the length of the variable-length byte code for `n` in bits.
#[must_use]
#[inline(always)]
pub const fn bit_len_vbyte(n: u64) -> usize {
    8 * byte_len_vbyte(n)
}
/// The number of bytes of the longest vbyte code for a `u64`; no
/// well-formed code is longer, and no well-formed code of this length
/// decodes to a value above [`u64::MAX`]. Used by the debug-only
/// malformed-input guards in the decoders, and to size [`OFFSETS`].
const MAX_VBYTE_LEN: usize = byte_len_vbyte(u64::MAX);

// The grouped codes treat ten-byte codes separately, as their 70-bit payload
// does not fit in a single read.
const _: () = assert!(MAX_VBYTE_LEN == 10);

/// The value of the first code of each length: `OFFSETS[h]` is the number of
/// values whose codes have fewer than `h + 1` bytes. The complete codes of
/// this module represent a value with `h + 1` bytes as `OFFSETS[h]` plus a
/// payload of `7(h + 1)` bits.
const OFFSETS: [u64; MAX_VBYTE_LEN] = {
    let mut offsets = [0; MAX_VBYTE_LEN];
    let mut h = 1;
    while h < MAX_VBYTE_LEN {
        offsets[h] = offsets[h - 1] + (1 << (7 * h));
        h += 1;
    }
    offsets
};

/// Trait for reading big-endian variable-length byte codes.
///
/// Note that the endianness of the code is independent
/// from the endianness of the underlying bit stream.
pub trait VByteBeRead<E: Endianness>: BitRead<E> {
    fn read_vbyte_be(&mut self) -> Result<u64, Self::Error>;
}

/// Trait for reading little-endian variable-length byte codes.
///
/// Note that the endianness of the code is independent
/// from the endianness of the underlying bit stream.
pub trait VByteLeRead<E: Endianness>: BitRead<E> {
    fn read_vbyte_le(&mut self) -> Result<u64, Self::Error>;
}

impl<E: Endianness, B: BitRead<E>> VByteBeRead<E> for B {
    #[inline(always)]
    fn read_vbyte_be(&mut self) -> Result<u64, Self::Error> {
        let mut byte = self.read_bits(8)?;
        let mut value = byte & 0x7F;
        // Malformed-input guards, compiled out of release builds: a vbyte
        // code for a u64 has at most MAX_VBYTE_LEN bytes and its value must
        // fit in a u64. The value is mirrored in u128 shadow arithmetic
        // because the u64 shift below drops overflowing bits silently.
        #[cfg(debug_assertions)]
        let (mut bytes, mut shadow) = (1_usize, u128::from(byte & 0x7F));
        while (byte >> 7) != 0 {
            value += 1;
            byte = self.read_bits(8)?;
            #[cfg(debug_assertions)]
            {
                bytes += 1;
                debug_assert!(
                    bytes <= MAX_VBYTE_LEN,
                    "malformed vbyte code: more than {} bytes",
                    MAX_VBYTE_LEN
                );
                shadow = ((shadow + 1) << 7) | u128::from(byte & 0x7F);
                debug_assert!(
                    shadow <= u128::from(u64::MAX),
                    "malformed vbyte code: the value does not fit in a u64"
                );
            }
            value = (value << 7) | (byte & 0x7F);
        }
        Ok(value)
    }
}

impl<E: Endianness, B: BitRead<E>> VByteLeRead<E> for B {
    #[inline(always)]
    fn read_vbyte_le(&mut self) -> Result<u64, Self::Error> {
        let mut result = 0;
        let mut shift = 0;
        // Malformed-input guards, compiled out of release builds; see
        // read_vbyte_be. The byte-count assertion also fires before the
        // shift amount can reach 64.
        #[cfg(debug_assertions)]
        let (mut bytes, mut shadow) = (0_usize, 0_u128);
        loop {
            let byte = self.read_bits(8)?;
            #[cfg(debug_assertions)]
            {
                bytes += 1;
                debug_assert!(
                    bytes <= MAX_VBYTE_LEN,
                    "malformed vbyte code: more than {} bytes",
                    MAX_VBYTE_LEN
                );
                shadow += u128::from(byte & 0x7F) << shift;
                if (byte >> 7) != 0 {
                    shadow += 1_u128 << (shift + 7);
                }
                debug_assert!(
                    shadow <= u128::from(u64::MAX),
                    "malformed vbyte code: the value does not fit in a u64"
                );
            }
            result += (byte & 0x7F) << shift;
            if (byte >> 7) == 0 {
                break;
            }
            shift += 7;
            result += 1 << shift;
        }
        Ok(result)
    }
}

/// Trait for reading grouped variable-length byte codes.
///
/// See [`VByteGroupedWrite`] for the definition of the code. The value is read
/// with a unary code and a fixed-width read, without a loop on the bytes of
/// the code, so decoding does not depend on predicting the length of the
/// code. As with the other decoders, nothing past the end of the code is read.
pub trait VByteGroupedRead<E: Endianness>: BitRead<E> {
    fn read_vbyte_grouped(&mut self) -> Result<u64, Self::Error>;
}

impl<E: Endianness, B: BitRead<E>> VByteGroupedRead<E> for B {
    #[inline(always)]
    fn read_vbyte_grouped(&mut self) -> Result<u64, Self::Error> {
        let h = self.read_unary()?;
        if let Ok(h @ 0..9) = usize::try_from(h) {
            // The payload has 7(h + 1) < 64 bits, and the sum is smaller than
            // OFFSETS[h + 1], so it cannot overflow.
            return Ok(OFFSETS[h] + self.read_bits(7 * (h + 1))?);
        }
        // Ten-byte codes, for values of 2⁶³ + 2⁵⁶ + … + 2⁷ and above: six
        // zeros and a 64-bit payload. Malformed-input guards, compiled out of
        // release builds, as in the other decoders; on malformed input,
        // release builds return an unspecified value.
        debug_assert!(
            h == 9,
            "malformed grouped vbyte code: {} > 9 leading zeros",
            h
        );
        let padding = self.read_bits(6)?;
        debug_assert!(
            padding == 0,
            "malformed grouped vbyte code: nonzero padding"
        );
        let payload = self.read_bits(64)?;
        debug_assert!(
            payload <= u64::MAX - OFFSETS[9],
            "malformed grouped vbyte code: the value does not fit in a u64"
        );
        Ok(OFFSETS[9].wrapping_add(payload))
    }
}

/// Trait for writing big-endian variable-length byte codes.
///
/// Note that the endianness of the code is independent
/// from the endianness of the underlying bit stream.
pub trait VByteBeWrite<E: Endianness>: BitWrite<E> {
    fn write_vbyte_be(&mut self, n: u64) -> Result<usize, Self::Error>;
}
/// Trait for writing little-endian variable-length byte codes.
///
/// Note that the endianness of the code is independent
/// from the endianness of the underlying bit stream.
pub trait VByteLeWrite<E: Endianness>: BitWrite<E> {
    fn write_vbyte_le(&mut self, n: u64) -> Result<usize, Self::Error>;
}

impl<E: Endianness, B: BitWrite<E>> VByteBeWrite<E> for B {
    #[inline(always)]
    fn write_vbyte_be(&mut self, mut n: u64) -> Result<usize, Self::Error> {
        let mut buf = [0u8; 10];
        let mut pos = buf.len() - 1;
        buf[pos] = (n & 0x7F) as u8;
        n >>= 7;
        while n != 0 {
            n -= 1;
            pos -= 1;
            buf[pos] = 0x80 | (n & 0x7F) as u8;
            n >>= 7;
        }
        let bytes_to_write = buf.len() - pos;
        for &byte in &buf[pos..] {
            self.write_bits(byte as u64, 8)?;
        }
        Ok(bytes_to_write * 8)
    }
}

impl<E: Endianness, B: BitWrite<E>> VByteLeWrite<E> for B {
    #[inline(always)]
    fn write_vbyte_le(&mut self, mut n: u64) -> Result<usize, Self::Error> {
        let mut len = 1;
        loop {
            let byte = (n & 0x7F) as u8;
            n >>= 7;
            if n != 0 {
                self.write_bits((byte | 0x80) as u64, 8)?;
            } else {
                self.write_bits(byte as u64, 8)?;
                break;
            }
            n -= 1;
            len += 1;
        }
        Ok(len * 8)
    }
}

/// Trait for writing grouped variable-length byte codes.
///
/// This code has the same lengths as the other complete codes of this module
/// ([`bit_len_vbyte`]), but it gathers the continuation information at the
/// start: a value represented with `h + 1` bytes is written as the unary code
/// of `h` (`h` zeros and a one), followed by the difference between the value
/// and the first value with a code of `h + 1` bytes, in `7(h + 1)` bits; for
/// ten-byte codes (values of 2⁶³ + 2⁵⁶ + … + 2⁷ and above) the difference is
/// written as six zeros followed by 64 bits.
///
/// The bits are written with [`BitWrite::write_unary`] and
/// [`BitWrite::write_bits`], so the byte order of the code follows the
/// endianness of the stream: on a big-endian stream, the first byte of a code
/// contains its length in leading zeros and the most significant bits of the
/// difference; on a little-endian stream, its length in trailing zeros and
/// the least significant bits.
pub trait VByteGroupedWrite<E: Endianness>: BitWrite<E> {
    fn write_vbyte_grouped(&mut self, n: u64) -> Result<usize, Self::Error>;
}

impl<E: Endianness, B: BitWrite<E>> VByteGroupedWrite<E> for B {
    #[inline(always)]
    fn write_vbyte_grouped(&mut self, n: u64) -> Result<usize, Self::Error> {
        let h = byte_len_vbyte(n) - 1;
        debug_assert!(h < MAX_VBYTE_LEN);
        // Lossless: h < MAX_VBYTE_LEN = 10.
        self.write_unary(h as u64)?;
        let payload = n - OFFSETS[h];
        if h < 9 {
            self.write_bits(payload, 7 * (h + 1))?;
        } else {
            self.write_bits(0, 6)?;
            self.write_bits(payload, 64)?;
        }
        Ok(8 * (h + 1))
    }
}

/// Writes a natural number to a byte stream using variable-length byte codes and
/// returns the number of bytes written.
///
/// This method just delegates to the correct endianness-specific method.
#[inline(always)]
#[cfg(feature = "std")]
pub fn vbyte_write<E: Endianness, W: std::io::Write>(
    n: u64,
    writer: &mut W,
) -> std::io::Result<usize> {
    if core::any::TypeId::of::<E>() == core::any::TypeId::of::<BigEndian>() {
        vbyte_write_be(n, writer)
    } else {
        vbyte_write_le(n, writer)
    }
}

/// Encode a natural number to a big-endian byte stream using variable-length
/// byte codes and return the number of bytes written.
#[inline(always)]
#[cfg(feature = "std")]
pub fn vbyte_write_be(mut n: u64, w: &mut impl std::io::Write) -> std::io::Result<usize> {
    let mut buf = [0u8; 10];
    let mut pos = buf.len() - 1;
    buf[pos] = (n & 0x7F) as u8;
    n >>= 7;
    while n != 0 {
        n -= 1;
        pos -= 1;
        buf[pos] = 0x80 | (n & 0x7F) as u8;
        n >>= 7;
    }
    let bytes_to_write = buf.len() - pos;
    w.write_all(&buf[pos..])?;
    Ok(bytes_to_write)
}

/// Encode a natural number to a little-endian byte stream using variable-length
/// byte codes and return the number of bytes written.
#[inline(always)]
#[cfg(feature = "std")]
pub fn vbyte_write_le(mut n: u64, writer: &mut impl std::io::Write) -> std::io::Result<usize> {
    let mut len = 1;
    loop {
        let byte = (n & 0x7F) as u8;
        n >>= 7;
        if n != 0 {
            writer.write_all(&[byte | 0x80])?;
        } else {
            writer.write_all(&[byte])?;
            break;
        }
        n -= 1;
        len += 1;
    }
    Ok(len)
}

/// Decode a natural number from a byte stream using variable-length byte codes.
///
/// This method just delegates to the correct endianness-specific method.
#[inline(always)]
#[cfg(feature = "std")]
pub fn vbyte_read<E: Endianness, R: std::io::Read>(reader: &mut R) -> std::io::Result<u64> {
    if core::any::TypeId::of::<E>() == core::any::TypeId::of::<BigEndian>() {
        vbyte_read_be(reader)
    } else {
        vbyte_read_le(reader)
    }
}

/// Decode a natural number from a big-endian byte stream using variable-length
/// byte codes.
#[inline(always)]
#[cfg(feature = "std")]
pub fn vbyte_read_be(reader: &mut impl std::io::Read) -> std::io::Result<u64> {
    let mut buf = [0u8; 1];
    let mut value: u64;
    reader.read_exact(&mut buf)?;
    value = (buf[0] & 0x7F) as u64;
    // Malformed-input guards, compiled out of release builds; see
    // read_vbyte_be in VByteBeRead.
    #[cfg(debug_assertions)]
    let (mut bytes, mut shadow) = (1_usize, u128::from(buf[0] & 0x7F));
    while (buf[0] >> 7) != 0 {
        value += 1;
        reader.read_exact(&mut buf)?;
        #[cfg(debug_assertions)]
        {
            bytes += 1;
            debug_assert!(
                bytes <= MAX_VBYTE_LEN,
                "malformed vbyte code: more than {} bytes",
                MAX_VBYTE_LEN
            );
            shadow = ((shadow + 1) << 7) | u128::from(buf[0] & 0x7F);
            debug_assert!(
                shadow <= u128::from(u64::MAX),
                "malformed vbyte code: the value does not fit in a u64"
            );
        }
        value = (value << 7) | ((buf[0] & 0x7F) as u64);
    }
    Ok(value)
}

/// Decode a natural number from a little-endian byte stream using
/// variable-length byte codes.
#[inline(always)]
#[cfg(feature = "std")]
pub fn vbyte_read_le(reader: &mut impl std::io::Read) -> std::io::Result<u64> {
    let mut result = 0;
    let mut shift = 0;
    let mut buffer = [0; 1];
    // Malformed-input guards, compiled out of release builds; see
    // read_vbyte_le in VByteLeRead.
    #[cfg(debug_assertions)]
    let (mut bytes, mut shadow) = (0_usize, 0_u128);
    loop {
        reader.read_exact(&mut buffer)?;
        let byte = buffer[0];
        #[cfg(debug_assertions)]
        {
            bytes += 1;
            debug_assert!(
                bytes <= MAX_VBYTE_LEN,
                "malformed vbyte code: more than {} bytes",
                MAX_VBYTE_LEN
            );
            shadow += u128::from(byte & 0x7F) << shift;
            if (byte >> 7) != 0 {
                shadow += 1_u128 << (shift + 7);
            }
            debug_assert!(
                shadow <= u128::from(u64::MAX),
                "malformed vbyte code: the value does not fit in a u64"
            );
        }
        result += ((byte & 0x7F) as u64) << shift;
        if (byte >> 7) == 0 {
            break;
        }
        shift += 7;
        result += 1 << shift;
    }
    Ok(result)
}

#[cfg(test)]
#[cfg(feature = "std")]
mod tests {
    #[allow(unused_imports)]
    use super::*;

    /// An 11-byte run of continuation bytes: one byte longer than the
    /// longest well-formed u64 code. Caught by the debug-only byte-count
    /// guard; release builds keep the unchecked decode paths.
    #[cfg(debug_assertions)]
    const OVERLONG: [u8; 12] = [0xFF; 12];

    /// A terminated ten-byte code whose payload exceeds u64::MAX. Caught by
    /// the debug-only u128 shadow accumulation (the u64 arithmetic would
    /// truncate silently).
    #[cfg(debug_assertions)]
    const HIGH_PAYLOAD: [u8; 10] = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F];

    macro_rules! malformed_tests {
        ($bit_be:ident, $bit_le:ident, $io_be:ident, $io_le:ident, $data:ident) => {
            #[test]
            #[cfg(debug_assertions)]
            #[should_panic(expected = "malformed vbyte code")]
            fn $bit_be() {
                use crate::prelude::{BufBitReader, MemWordReader};
                let mut r = <BufBitReader<crate::traits::BE, _>>::new(MemWordReader::new(&$data));
                let _ = r.read_vbyte_be();
            }

            #[test]
            #[cfg(debug_assertions)]
            #[should_panic(expected = "malformed vbyte code")]
            fn $bit_le() {
                use crate::prelude::{BufBitReader, MemWordReader};
                let mut r = <BufBitReader<crate::traits::LE, _>>::new(MemWordReader::new(&$data));
                let _ = r.read_vbyte_le();
            }

            #[test]
            #[cfg(debug_assertions)]
            #[should_panic(expected = "malformed vbyte code")]
            fn $io_be() {
                let _ = vbyte_read_be(&mut std::io::Cursor::new(&$data));
            }

            #[test]
            #[cfg(debug_assertions)]
            #[should_panic(expected = "malformed vbyte code")]
            fn $io_le() {
                let _ = vbyte_read_le(&mut std::io::Cursor::new(&$data));
            }
        };
    }

    malformed_tests!(
        test_overlong_bit_be,
        test_overlong_bit_le,
        test_overlong_io_be,
        test_overlong_io_le,
        OVERLONG
    );
    malformed_tests!(
        test_high_payload_bit_be,
        test_high_payload_bit_le,
        test_high_payload_io_be,
        test_high_payload_io_le,
        HIGH_PAYLOAD
    );

    const UPPER_BOUND_1: u64 = 128;
    const UPPER_BOUND_2: u64 = 128_u64.pow(2) + UPPER_BOUND_1;
    const UPPER_BOUND_3: u64 = 128_u64.pow(3) + UPPER_BOUND_2;
    const UPPER_BOUND_4: u64 = 128_u64.pow(4) + UPPER_BOUND_3;
    const UPPER_BOUND_5: u64 = 128_u64.pow(5) + UPPER_BOUND_4;
    const UPPER_BOUND_6: u64 = 128_u64.pow(6) + UPPER_BOUND_5;
    const UPPER_BOUND_7: u64 = 128_u64.pow(7) + UPPER_BOUND_6;
    const UPPER_BOUND_8: u64 = 128_u64.pow(8) + UPPER_BOUND_7;

    macro_rules! impl_tests {
        ($test_name:ident, $E:ty) => {
            #[test]
            fn $test_name() -> std::io::Result<()> {
                const MAX: usize = 1 << 20;
                const MIN: usize = 0;
                let mut buffer = std::io::Cursor::new(Vec::with_capacity(128));
                let mut lens = Vec::new();

                for i in MIN..MAX {
                    lens.push(vbyte_write::<$E, _>(i as _, &mut buffer)?);
                }
                buffer.set_position(0);
                for (i, l) in (MIN..MAX).zip(lens.iter()) {
                    let j = vbyte_read::<$E, _>(&mut buffer)?;
                    assert_eq!(byte_len_vbyte(i as _), *l);
                    assert_eq!(j, i as u64);
                }

                let values = [
                    0,
                    UPPER_BOUND_1 - 1,
                    UPPER_BOUND_1 + 1,
                    UPPER_BOUND_2 - 1,
                    UPPER_BOUND_2 + 1,
                    UPPER_BOUND_3 - 1,
                    UPPER_BOUND_3 + 1,
                    UPPER_BOUND_4 - 1,
                    UPPER_BOUND_4 + 1,
                    UPPER_BOUND_5 - 1,
                    UPPER_BOUND_5 + 1,
                    UPPER_BOUND_6 - 1,
                    UPPER_BOUND_6 + 1,
                    UPPER_BOUND_7 - 1,
                    UPPER_BOUND_7 + 1,
                    UPPER_BOUND_8 - 1,
                    UPPER_BOUND_8 + 1,
                    u64::MAX,
                ];

                let tell: u64 = buffer.position();
                for &i in values.iter() {
                    vbyte_write::<$E, _>(i, &mut buffer)?;
                }
                buffer.set_position(tell);
                for &i in values.iter() {
                    assert_eq!(i, vbyte_read::<$E, _>(&mut buffer)?);
                }
                Ok(())
            }
        };
    }

    impl_tests!(test_vbytes_be, BE);
    impl_tests!(test_vbytes_le, LE);

    /// The values at every code-length boundary of the grouped codes, and the
    /// extremes, padded with one-byte codes so that they fill whole u64 words.
    fn grouped_values() -> Vec<u64> {
        let mut values = vec![0, 1, u64::MAX - 1, u64::MAX];
        for &offset in &OFFSETS[1..] {
            values.extend([offset - 1, offset, offset + 1]);
        }
        let bits = |values: &[u64]| -> usize { values.iter().map(|&v| bit_len_vbyte(v)).sum() };
        while bits(&values) % 64 != 0 {
            values.push(0);
        }
        values
    }

    /// The layout of grouped codes on both stream endiannesses.
    #[test]
    fn test_grouped_layout() {
        use crate::prelude::*;

        macro_rules! bytes {
            ($E:ty, $value:expr) => {{
                let mut words = Vec::<u64>::new();
                let mut w = BufBitWriter::<$E, _>::new(MemWordWriterVec::new(&mut words));
                assert_eq!(
                    w.write_vbyte_grouped($value).unwrap(),
                    bit_len_vbyte($value)
                );
                drop(w);
                words[0].to_ne_bytes()
            }};
        }
        // One zero (h = 0 is just the one), then the value in 7 bits.
        assert_eq!(bytes!(BE, 5)[..1], [0b1000_0101]);
        assert_eq!(bytes!(LE, 5)[..1], [0b0000_1011]);
        // 300 = 128 + 172: one zero, a one, then 172 in 14 bits.
        assert_eq!(bytes!(BE, 300)[..2], [0b0100_0000, 0b1010_1100]);
        assert_eq!(bytes!(LE, 300)[..2], [0b1011_0010, 0b0000_0010]);
        // The first value with two bytes has a zero difference.
        assert_eq!(bytes!(BE, 128)[..2], [0b0100_0000, 0]);
        assert_eq!(bytes!(LE, 128)[..2], [0b0000_0010, 0]);
    }

    /// Round trip at every code-length boundary with read words of 16, 32,
    /// and 64 bits, and with an unbuffered reader; the stream ends exactly
    /// with the last code, and reading past it fails.
    #[test]
    fn test_grouped_round_trip() {
        use crate::prelude::*;

        let values = grouped_values();
        macro_rules! check {
            ($E:ty, $W:ty, $reader:ident) => {{
                let mut words = Vec::<$W>::new();
                let mut w = BufBitWriter::<$E, _>::new(MemWordWriterVec::new(&mut words));
                for &v in &values {
                    assert_eq!(w.write_vbyte_grouped(v).unwrap(), bit_len_vbyte(v), "{v}");
                }
                drop(w);
                let mut r = $reader::<$E, _>::new(MemWordReader::new(&words[..]));
                for &v in &values {
                    assert_eq!(r.read_vbyte_grouped().unwrap(), v);
                }
                assert!(r.read_vbyte_grouped().is_err());
            }};
        }
        check!(BE, u16, BufBitReader);
        check!(LE, u16, BufBitReader);
        check!(BE, u32, BufBitReader);
        check!(LE, u32, BufBitReader);
        check!(BE, u64, BufBitReader);
        check!(LE, u64, BufBitReader);
        check!(BE, u64, BitReader);
        check!(LE, u64, BitReader);
    }

    /// Decoding through a streaming backend does not read past the last code.
    #[test]
    fn test_grouped_no_read_past_end() {
        use crate::prelude::*;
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

        let values = grouped_values();
        macro_rules! check {
            ($E:ty, $W:ty) => {{
                let mut words = Vec::<$W>::new();
                let mut w = BufBitWriter::<$E, _>::new(MemWordWriterVec::new(&mut words));
                for &v in &values {
                    w.write_vbyte_grouped(v).unwrap();
                }
                drop(w);
                let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
                let mut r =
                    BufBitReader::<$E, _>::new(WordAdapter::<$W, _>::new(NoReadPastEnd(&bytes)));
                for &v in &values {
                    assert_eq!(r.read_vbyte_grouped().unwrap(), v);
                }
            }};
        }
        check!(BE, u16);
        check!(LE, u16);
        check!(BE, u32);
        check!(LE, u32);
        check!(BE, u64);
        check!(LE, u64);
    }

    /// Malformed grouped codes trigger the debug-only guards: more than nine
    /// leading zeros, nonzero padding in a ten-byte code, and a ten-byte code
    /// whose value does not fit in a u64.
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "malformed grouped vbyte code: 10 > 9 leading zeros")]
    fn test_grouped_overlong() {
        use crate::prelude::{BufBitReader, MemWordReader};
        let data: [u8; 12] = [0x00, 0x20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut r = <BufBitReader<crate::traits::BE, _>>::new(MemWordReader::new(&data));
        let _ = r.read_vbyte_grouped();
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "malformed grouped vbyte code: nonzero padding")]
    fn test_grouped_padding() {
        use crate::prelude::{BufBitReader, MemWordReader};
        let data: [u8; 10] = [0x00, 0x41, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut r = <BufBitReader<crate::traits::BE, _>>::new(MemWordReader::new(&data));
        let _ = r.read_vbyte_grouped();
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "malformed grouped vbyte code: the value does not fit in a u64")]
    fn test_grouped_high_payload() {
        use crate::prelude::{BufBitReader, MemWordReader};
        let data: [u8; 10] = [0x00, 0x40, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
        let mut r = <BufBitReader<crate::traits::BE, _>>::new(MemWordReader::new(&data));
        let _ = r.read_vbyte_grouped();
    }
}
