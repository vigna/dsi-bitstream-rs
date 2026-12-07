/*
 * SPDX-FileCopyrightText: 2023 Tommaso Fontana
 * SPDX-FileCopyrightText: 2023 Inria
 * SPDX-FileCopyrightText: 2023 Sebastiano Vigna
 *
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 */

use core::any::TypeId;
use core::{mem, ptr};

use crate::codes::params::{DefaultWriteParams, WriteParams};
use crate::traits::*;
#[cfg(feature = "mem_dbg")]
use mem_dbg::{MemDbg, MemSize};
use num_primitive::{PrimitiveInteger, PrimitiveNumber, PrimitiveNumberAs};

/// An implementation of [`BitWrite`] for a [`WordWrite`].
///
/// This implementation uses a bit buffer to store bits that are not yet
/// written. The size of the bit buffer is the size of the word used by the
/// [`WordWrite`], which on most platforms should be `usize`.
///
/// The additional type parameter `WP` is used to select the parameters for the
/// instantaneous codes, but the casual user should be happy with the default
/// value. See [`WriteParams`] for more details.
///
/// The convenience functions [`from_path`] and [`from_file`] (requiring the
/// `std` feature) create a [`BufBitWriter`] around a buffered file writer.
///
/// For additional flexibility, when the `std` feature is enabled, this
/// structure implements [`std::io::Write`]. Note that because of coherence
/// rules it is not possible to implement [`std::io::Write`] for a generic
/// [`BitWrite`].
///
/// # Panics on drop
///
/// The [`Drop`] implementation flushes the buffer, which requires writing to
/// the backend. If the backend write fails, the drop will panic. To handle
/// errors gracefully, call [`flush`] or [`into_inner`] explicitly before
/// dropping.
///
/// [`flush`]: BitWrite::flush
/// [`into_inner`]: Self::into_inner

#[derive(Debug)]
#[cfg_attr(feature = "mem_dbg", derive(MemDbg, MemSize))]
pub struct BufBitWriter<E: Endianness, WW: WordWrite, WP: WriteParams = DefaultWriteParams> {
    /// The [`WordWrite`] to which we will write words.
    backend: WW,
    /// The buffer where we store bits until we have a word's worth of them. It
    /// might be empty, but it is never full. Only the lower (BE) or upper (LE)
    /// `WW::Word::BITS - space_left_in_buffer`
    /// bits are valid: the rest have undefined value.
    buffer: WW::Word,
    /// Number of upper (BE) or lower (LE) free bits in the buffer. It is always greater than zero.
    space_left_in_buffer: usize,
    _marker: core::marker::PhantomData<(E, WP)>,
}

impl<E: Endianness, WW: WordWrite + Default, WP: WriteParams> Default for BufBitWriter<E, WW, WP>
where
    BufBitWriter<E, WW, WP>: BitWrite<E>,
{
    fn default() -> Self {
        Self::new(WW::default())
    }
}

/// Creates a new [`BufBitWriter`] with [default write parameters] from a file
/// path using the provided endianness and write word.
///
/// The file will be created if it does not exist, and truncated if it already
/// exists.
///
/// # Examples
///
/// ```no_run
/// use dsi_bitstream::prelude::*;
/// let mut writer = buf_bit_writer::from_path::<LE, u64>("data.bin")?;
/// # Ok::<(), Box<dyn core::error::Error>>(())
/// ```
///
/// [default write parameters]: `DefaultWriteParams`
#[cfg(feature = "std")]
pub fn from_path<E: Endianness, W: Word>(
    path: impl AsRef<std::path::Path>,
) -> std::io::Result<
    BufBitWriter<E, super::WordAdapter<W, std::io::BufWriter<std::fs::File>>, DefaultWriteParams>,
>
where
    W::Bytes: AsRef<[u8]>,
{
    Ok(from_file::<E, W>(std::fs::File::create(path)?))
}

/// Creates a new [`BufBitWriter`] with [default write parameters] from a file
/// using the provided endianness and write word.
///
/// See also [`from_path`] for a version that takes a path.
///
/// [default write parameters]: `DefaultWriteParams`
#[must_use]
#[cfg(feature = "std")]
pub fn from_file<E: Endianness, W: Word>(
    file: std::fs::File,
) -> BufBitWriter<E, super::WordAdapter<W, std::io::BufWriter<std::fs::File>>, DefaultWriteParams>
where
    W::Bytes: AsRef<[u8]>,
{
    BufBitWriter::<E, super::WordAdapter<W, std::io::BufWriter<std::fs::File>>>::new(
        super::WordAdapter::new(std::io::BufWriter::new(file)),
    )
}

impl<E: Endianness, WW: WordWrite, WP: WriteParams> BufBitWriter<E, WW, WP> {
    const WORD_BITS: usize = WW::Word::BITS as usize;

    /// Creates a new [`BufBitWriter`] around a [`WordWrite`].
    ///
    /// # Examples
    /// ```
    /// #[cfg(not(feature = "std"))]
    /// # fn main() {}
    /// # #[cfg(feature = "std")]
    /// # fn main() {
    /// use dsi_bitstream::prelude::*;
    /// let buffer = Vec::<usize>::new();
    /// let word_writer = MemWordWriterVec::new(buffer);
    /// let mut buf_bit_writer = <BufBitWriter<BE, _>>::new(word_writer);
    /// # }
    /// ```
    #[must_use]
    pub const fn new(backend: WW) -> Self {
        Self {
            backend,
            buffer: WW::Word::ZERO,
            space_left_in_buffer: Self::WORD_BITS,
            _marker: core::marker::PhantomData,
        }
    }
}

impl<E: Endianness, WW: WordWrite, WP: WriteParams> BufBitWriter<E, WW, WP>
where
    BufBitWriter<E, WW, WP>: BitWrite<E>,
{
    /// Returns the backend, consuming this writer after [flushing it].
    ///
    /// # Errors
    ///
    /// If the flush fails, the flush error is returned and the backend is
    /// dropped, together with the buffered bits.
    ///
    /// [flushing it]: BufBitWriter::flush
    pub fn into_inner(mut self) -> Result<WW, <Self as BitWrite<E>>::Error> {
        let flush_result = self.flush();
        // SAFETY: forget(self) prevents double dropping backend; moreover,
        // it prevents the drop-time flush from running (and panicking)
        // after a failed flush
        let backend = unsafe { ptr::read(&self.backend) };
        mem::forget(self);
        flush_result.map(|_| backend)
    }
}

/// Helper function that flushes a [`BufBitWriter`] in big-endian fashion.
///
/// The endianness is hardwired because the function is called
/// from [`BufBitWriter::drop`] using a check on the
/// [`TypeId`] of the endianness.
fn flush_be<E: Endianness, WW: WordWrite, WP: WriteParams>(
    buf_bit_writer: &mut BufBitWriter<E, WW, WP>,
) -> Result<usize, WW::Error> {
    let to_flush = WW::Word::BITS as usize - buf_bit_writer.space_left_in_buffer;
    if to_flush != 0 {
        // The outgoing word is computed in a local so that a failed write
        // leaves the writer state unchanged and the flush can be retried
        let word = buf_bit_writer.buffer << buf_bit_writer.space_left_in_buffer;
        buf_bit_writer.backend.write_word(word.to_be())?;
        buf_bit_writer.space_left_in_buffer = WW::Word::BITS as usize;
    }
    buf_bit_writer.backend.flush()?;
    Ok(to_flush)
}

impl<WW: WordWrite, WP: WriteParams> BitWrite<BE> for BufBitWriter<BE, WW, WP>
where
    u64: PrimitiveNumberAs<WW::Word>,
{
    type Error = <WW as WordWrite>::Error;

    fn flush(&mut self) -> Result<usize, Self::Error> {
        flush_be(self)
    }

    #[allow(unused_mut)]
    #[inline(always)]
    fn write_bits(&mut self, mut value: u64, num_bits: usize) -> Result<usize, Self::Error> {
        debug_assert!(num_bits <= 64);
        #[cfg(feature = "checks")]
        assert!(
            value & (1_u128 << num_bits).wrapping_sub(1) as u64 == value,
            "Error: value {} does not fit in {} bits",
            value,
            num_bits
        );
        debug_assert!(self.space_left_in_buffer > 0);

        #[cfg(test)]
        if num_bits < 64 {
            // We put garbage in the higher bits for testing
            value |= u64::MAX << num_bits;
        }

        // Easy way out: we fit the buffer
        if num_bits < self.space_left_in_buffer {
            self.buffer <<= num_bits;
            // Clean up bits higher than num_bits
            self.buffer |= value.as_to() & !(WW::Word::MAX << num_bits as u32);
            self.space_left_in_buffer -= num_bits;
            return Ok(num_bits);
        }

        // Load the bottom of the buffer, if necessary, and dump the whole
        // buffer. The outgoing word is computed in a local so that a failed
        // write leaves the buffer state consistent; it is built in two steps
        // rather than a single `|` expression, which lets the optimizer keep
        // the hot buffer-fitting path above register-lean (a single combined
        // expression here pessimized the code that inlines this method, e.g.
        // Golomb writes, by ~30%).
        // The first shift on value discards bits higher than num_bits
        let mut word: WW::Word = self.buffer << (self.space_left_in_buffer - 1) << 1;
        word |= (value << (64 - num_bits) >> (64 - self.space_left_in_buffer)).as_to();
        self.backend.write_word(word.to_be())?;

        let mut to_write = num_bits - self.space_left_in_buffer;

        for _ in 0..to_write / (Self::WORD_BITS) {
            to_write -= Self::WORD_BITS;
            if let Err(error) = self.backend.write_word((value >> to_write).as_to().to_be()) {
                // The first word already consumed all previously buffered bits.
                self.space_left_in_buffer = Self::WORD_BITS;
                return Err(error);
            }
        }

        self.space_left_in_buffer = Self::WORD_BITS - to_write;
        self.buffer = value.as_to();
        Ok(num_bits)
    }

    #[inline(always)]
    #[allow(clippy::collapsible_if)]
    fn write_unary(&mut self, mut n: u64) -> Result<usize, Self::Error> {
        debug_assert!(n < u64::MAX);
        debug_assert!(self.space_left_in_buffer > 0);

        let code_length = n + 1;

        // Easy way out: we fit the buffer
        if code_length <= self.space_left_in_buffer as u64 {
            self.space_left_in_buffer -= code_length as usize;
            self.buffer = self.buffer << n << 1;
            self.buffer |= WW::Word::ONE;
            if self.space_left_in_buffer == 0 {
                self.backend.write_word(self.buffer.to_be())?;
                self.space_left_in_buffer = Self::WORD_BITS;
            }
            return Ok(code_length as usize);
        }

        // The outgoing word is computed in a local so that a failed write
        // leaves the buffer state consistent
        let word: WW::Word = self.buffer << (self.space_left_in_buffer - 1) << 1;
        self.backend.write_word(word.to_be())?;

        n -= self.space_left_in_buffer as u64;

        for _ in 0..n / WW::Word::BITS as u64 {
            self.backend.write_word(WW::Word::ZERO)?;
        }

        n %= WW::Word::BITS as u64;

        if n == WW::Word::BITS as u64 - 1 {
            self.backend.write_word(WW::Word::ONE.to_be())?;
            self.space_left_in_buffer = Self::WORD_BITS;
        } else {
            self.buffer = WW::Word::ONE;
            self.space_left_in_buffer = Self::WORD_BITS - (n as usize + 1);
        }

        Ok(code_length as usize)
    }

    #[cfg(not(feature = "no_copy_impls"))]
    fn copy_from<F: Endianness, R: BitRead<F>>(
        &mut self,
        bit_read: &mut R,
        mut n: u64,
    ) -> Result<(), CopyError<R::Error, Self::Error>> {
        // Copy at most 64 bits at a time, as read_bits returns at most 64
        // bits, but the buffer word might be larger
        while n > 0 {
            let m = Ord::min(Ord::min(n, 64), self.space_left_in_buffer as u64) as usize;
            let bits = bit_read.read_bits(m).map_err(CopyError::ReadError)?;
            // m >= 1, so the two-step shift is valid even when m == WORD_BITS
            self.buffer = (self.buffer << (m - 1) << 1) | bits.as_to();
            self.space_left_in_buffer -= m;
            n -= m as u64;
            if self.space_left_in_buffer == 0 {
                self.backend
                    .write_word(self.buffer.to_be())
                    .map_err(CopyError::WriteError)?;
                self.space_left_in_buffer = Self::WORD_BITS;
            }
        }

        Ok(())
    }
}

/// Helper function that flushes a [`BufBitWriter`] in little-endian fashion.
///
/// The endianness is hardwired because the function is called
/// from [`BufBitWriter::drop`] using a check on the
/// [`TypeId`] of the endianness.
fn flush_le<E: Endianness, WW: WordWrite, WP: WriteParams>(
    buf_bit_writer: &mut BufBitWriter<E, WW, WP>,
) -> Result<usize, WW::Error> {
    let to_flush = WW::Word::BITS as usize - buf_bit_writer.space_left_in_buffer;
    if to_flush != 0 {
        // The outgoing word is computed in a local so that a failed write
        // leaves the writer state unchanged and the flush can be retried
        let word = buf_bit_writer.buffer >> buf_bit_writer.space_left_in_buffer;
        buf_bit_writer.backend.write_word(word.to_le())?;
        buf_bit_writer.space_left_in_buffer = WW::Word::BITS as usize;
    }
    buf_bit_writer.backend.flush()?;
    Ok(to_flush)
}

impl<WW: WordWrite, WP: WriteParams> BitWrite<LE> for BufBitWriter<LE, WW, WP>
where
    u64: PrimitiveNumberAs<WW::Word>,
{
    type Error = <WW as WordWrite>::Error;

    fn flush(&mut self) -> Result<usize, Self::Error> {
        flush_le(self)
    }

    #[inline(always)]
    fn write_bits(&mut self, mut value: u64, num_bits: usize) -> Result<usize, Self::Error> {
        debug_assert!(num_bits <= 64);
        #[cfg(feature = "checks")]
        assert!(
            value & (1_u128 << num_bits).wrapping_sub(1) as u64 == value,
            "Error: value {} does not fit in {} bits",
            value,
            num_bits
        );
        debug_assert!(self.space_left_in_buffer > 0);

        #[cfg(test)]
        if num_bits < 64 {
            // We put garbage in the higher bits for testing
            value |= u64::MAX << num_bits;
        }

        // Easy way out: we fit the buffer
        if num_bits < self.space_left_in_buffer {
            self.buffer >>= num_bits;
            // Clean up bits higher than num_bits
            self.buffer |=
                (value.as_to() & !(WW::Word::MAX << num_bits as u32)).rotate_right(num_bits as u32);
            self.space_left_in_buffer -= num_bits;
            return Ok(num_bits);
        }

        // Load the top of the buffer, if necessary, and dump the whole
        // buffer. The outgoing word is computed in a local so that a failed
        // write leaves the buffer state consistent.
        let word: WW::Word = (self.buffer >> (self.space_left_in_buffer - 1) >> 1)
            | (value.as_to() << (Self::WORD_BITS - self.space_left_in_buffer));
        self.backend.write_word(word.to_le())?;

        let to_write = num_bits - self.space_left_in_buffer;
        value = value >> (self.space_left_in_buffer - 1) >> 1;

        for _ in 0..to_write / (Self::WORD_BITS) {
            if let Err(error) = self.backend.write_word(value.as_to().to_le()) {
                // The first word already consumed all previously buffered bits.
                self.space_left_in_buffer = Self::WORD_BITS;
                return Err(error);
            }
            // This cannot be executed with WW::Word::BITS >= 64
            value >>= WW::Word::BITS;
        }

        self.space_left_in_buffer = Self::WORD_BITS - to_write % (Self::WORD_BITS);
        self.buffer = value.as_to().rotate_right(to_write as u32);
        Ok(num_bits)
    }

    #[inline(always)]
    #[allow(clippy::collapsible_if)]
    fn write_unary(&mut self, mut n: u64) -> Result<usize, Self::Error> {
        debug_assert!(n < u64::MAX);
        debug_assert!(self.space_left_in_buffer > 0);

        let code_length = n + 1;

        // Easy way out: we fit the buffer
        if code_length <= self.space_left_in_buffer as u64 {
            self.space_left_in_buffer -= code_length as usize;
            self.buffer = self.buffer >> n >> 1;
            self.buffer |= WW::Word::ONE << (Self::WORD_BITS - 1);
            if self.space_left_in_buffer == 0 {
                self.backend.write_word(self.buffer.to_le())?;
                self.space_left_in_buffer = Self::WORD_BITS;
            }
            return Ok(code_length as usize);
        }

        // The outgoing word is computed in a local so that a failed write
        // leaves the buffer state consistent
        let word: WW::Word = self.buffer >> (self.space_left_in_buffer - 1) >> 1;
        self.backend.write_word(word.to_le())?;

        n -= self.space_left_in_buffer as u64;

        for _ in 0..n / WW::Word::BITS as u64 {
            self.backend.write_word(WW::Word::ZERO)?;
        }

        n %= WW::Word::BITS as u64;

        if n == WW::Word::BITS as u64 - 1 {
            self.backend
                .write_word((WW::Word::ONE << (Self::WORD_BITS - 1)).to_le())?;
            self.space_left_in_buffer = Self::WORD_BITS;
        } else {
            self.buffer = WW::Word::ONE << (Self::WORD_BITS - 1);
            self.space_left_in_buffer = Self::WORD_BITS - (n as usize + 1);
        }

        Ok(code_length as usize)
    }

    #[cfg(not(feature = "no_copy_impls"))]
    fn copy_from<F: Endianness, R: BitRead<F>>(
        &mut self,
        bit_read: &mut R,
        mut n: u64,
    ) -> Result<(), CopyError<R::Error, Self::Error>> {
        // Copy at most 64 bits at a time, as read_bits returns at most 64
        // bits, but the buffer word might be larger
        while n > 0 {
            let m = Ord::min(Ord::min(n, 64), self.space_left_in_buffer as u64) as usize;
            let bits = bit_read.read_bits(m).map_err(CopyError::ReadError)?;
            // The new bits go at the top of the buffer: the rotation moves
            // the m lowest bits (the remaining bits are zero) to the top;
            // m >= 1, so the two-step shift is valid even when m == WORD_BITS
            self.buffer = (self.buffer >> (m - 1) >> 1) | bits.as_to().rotate_right(m as u32);
            self.space_left_in_buffer -= m;
            n -= m as u64;
            if self.space_left_in_buffer == 0 {
                self.backend
                    .write_word(self.buffer.to_le())
                    .map_err(CopyError::WriteError)?;
                self.space_left_in_buffer = Self::WORD_BITS;
            }
        }

        Ok(())
    }
}

impl<E: Endianness, WW: WordWrite, WP: WriteParams> core::ops::Drop for BufBitWriter<E, WW, WP> {
    fn drop(&mut self) {
        if TypeId::of::<E>() == TypeId::of::<LE>() {
            flush_le(self).unwrap();
        } else {
            // TypeId::of::<E>() == TypeId::of::<BE>()
            flush_be(self).unwrap();
        }
    }
}

#[cfg(feature = "std")]
impl<WW: WordWrite, WP: WriteParams> std::io::Write for BufBitWriter<BE, WW, WP>
where
    u64: PrimitiveNumberAs<WW::Word>,
{
    #[inline(always)]
    /// Note that on a backend error the internal bit buffer may be left in
    /// an inconsistent state, so a failed write poisons the writer: retrying
    /// the write (as, e.g., [`std::io::Write::write_all`] does after a
    /// partial write) can corrupt the stream. Treat any error from this
    /// interface as fatal for the stream.
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut iter = buf.chunks_exact(8);

        for word in &mut iter {
            self.write_bits(u64::from_be_bytes(word.try_into().unwrap()), 64)
                .map_err(|_| std::io::Error::other("could not write bits to stream"))?;
        }

        let rem = iter.remainder();
        if !rem.is_empty() {
            let mut word = 0;
            let bits = rem.len() * 8;
            for byte in rem.iter() {
                word <<= 8;
                word |= *byte as u64;
            }
            self.write_bits(word, bits)
                .map_err(|_| std::io::Error::other("could not write bits to stream"))?;
        }

        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        flush_be(self).map_err(|_| std::io::Error::other("could not flush bits to stream"))?;
        Ok(())
    }
}

#[cfg(feature = "std")]
impl<WW: WordWrite, WP: WriteParams> std::io::Write for BufBitWriter<LE, WW, WP>
where
    u64: PrimitiveNumberAs<WW::Word>,
{
    #[inline(always)]
    /// Note that on a backend error the internal bit buffer may be left in
    /// an inconsistent state, so a failed write poisons the writer: retrying
    /// the write (as, e.g., [`std::io::Write::write_all`] does after a
    /// partial write) can corrupt the stream. Treat any error from this
    /// interface as fatal for the stream.
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut iter = buf.chunks_exact(8);

        for word in &mut iter {
            self.write_bits(u64::from_le_bytes(word.try_into().unwrap()), 64)
                .map_err(|_| std::io::Error::other("could not write bits to stream"))?;
        }

        let rem = iter.remainder();
        if !rem.is_empty() {
            let mut word = 0;
            let bits = rem.len() * 8;
            for byte in rem.iter().rev() {
                word <<= 8;
                word |= *byte as u64;
            }
            self.write_bits(word, bits)
                .map_err(|_| std::io::Error::other("could not write bits to stream"))?;
        }

        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        flush_le(self).map_err(|_| std::io::Error::other("could not flush bits to stream"))?;
        Ok(())
    }
}

#[cfg(test)]
#[cfg(feature = "std")]
mod tests {
    use super::*;
    use crate::prelude::MemWordWriterVec;
    use std::io::Write;

    #[test]
    fn test_write() -> Result<(), Box<dyn core::error::Error>> {
        let data = [
            0x90, 0x2d, 0xd0, 0x26, 0xdf, 0x89, 0xbb, 0x7e, 0x3a, 0xd6, 0xc6, 0x96, 0x73, 0xe9,
            0x9d, 0xc9, 0x2a, 0x77, 0x82, 0xa9, 0xe6, 0x4b, 0x53, 0xcc, 0x83, 0x80, 0x4a, 0xf3,
            0xcd, 0xe3, 0x50, 0x4e, 0x45, 0x4a, 0x3a, 0x42, 0x00, 0x4b, 0x4d, 0xbe, 0x4c, 0x88,
            0x24, 0xf2, 0x4b, 0x6b, 0xbd, 0x79, 0xeb, 0x74, 0xbc, 0xe8, 0x7d, 0xff, 0x4b, 0x3d,
            0xa7, 0xd6, 0x0d, 0xef, 0x9c, 0x5b, 0xb3, 0xec, 0x94, 0x97, 0xcc, 0x8b, 0x41, 0xe1,
            0x9c, 0xcc, 0x1a, 0x03, 0x58, 0xc4, 0xfb, 0xd0, 0xc0, 0x10, 0xe2, 0xa0, 0xc9, 0xac,
            0xa7, 0xbb, 0x50, 0xf6, 0x5c, 0x87, 0x68, 0x0f, 0x42, 0x93, 0x3f, 0x2e, 0x28, 0x28,
            0x76, 0x83, 0x9b, 0xeb, 0x12, 0xe0, 0x4f, 0xc5, 0xb0, 0x8d, 0x14, 0xda, 0x3b, 0xdf,
            0xd3, 0x4b, 0x80, 0xd1, 0xfc, 0x87, 0x85, 0xae, 0x54, 0xc7, 0x45, 0xc9, 0x38, 0x43,
            0xa7, 0x9f, 0xdd, 0xa9, 0x71, 0xa7, 0x52, 0x36, 0x82, 0xff, 0x49, 0x55, 0xdb, 0x84,
            0xc2, 0x95, 0xad, 0x45, 0x80, 0xc6, 0x02, 0x80, 0xf8, 0xfc, 0x86, 0x79, 0xae, 0xb9,
            0x57, 0xe7, 0x3b, 0x33, 0x64, 0xa8,
        ];

        for i in 0..data.len() {
            let mut buffer = Vec::<u64>::new();
            let mut writer = BufBitWriter::<BE, _>::new(MemWordWriterVec::new(&mut buffer));

            writer.write_all(&data[..i])?;
            std::io::Write::flush(&mut writer)?;

            let buffer = writer.into_inner()?.into_inner();
            assert_eq!(unsafe { &buffer.align_to::<u8>().1[..i] }, &data[..i]);

            let mut buffer = Vec::<u64>::new();
            let mut writer = BufBitWriter::<LE, _>::new(MemWordWriterVec::new(&mut buffer));

            writer.write_all(&data[..i])?;
            std::io::Write::flush(&mut writer)?;

            let buffer = writer.into_inner()?.into_inner();
            assert_eq!(unsafe { &buffer.align_to::<u8>().1[..i] }, &data[..i]);
        }
        Ok(())
    }

    #[test]
    fn test_into_inner_error() {
        use crate::prelude::MemWordWriterSlice;
        // Regression test: into_inner used to panic in the drop-time
        // flush when the flush of the buffered bits failed
        let mut slice = [0_u64; 1];
        let mut writer = BufBitWriter::<BE, _>::new(MemWordWriterSlice::new(&mut slice));
        writer.write_bits(0xAAAA_AAAA, 32).unwrap();
        // This fills the backend
        writer.write_bits(0x5555_5555, 32).unwrap();
        // These bits cannot be flushed
        writer.write_bits(0x3333_3333, 32).unwrap();
        assert!(writer.into_inner().is_err());
    }

    macro_rules! test_buf_bit_writer {
        ($f: ident, $word:ty) => {
            #[test]
            fn $f() -> Result<(), Box<dyn core::error::Error + Send + Sync + 'static>> {
                #[allow(unused_imports)]
                use crate::{
                    codes::{GammaRead, GammaWrite},
                    prelude::{
                        BufBitReader, DeltaRead, DeltaWrite, MemWordReader, len_delta, len_gamma,
                    },
                };

                use rand::{RngExt, SeedableRng, rngs::SmallRng};

                let mut buffer_be: Vec<$word> = vec![];
                let mut buffer_le: Vec<$word> = vec![];
                let mut big = BufBitWriter::<BE, _>::new(MemWordWriterVec::new(&mut buffer_be));
                let mut little = BufBitWriter::<LE, _>::new(MemWordWriterVec::new(&mut buffer_le));

                let mut r = SmallRng::seed_from_u64(0);
                const ITER: usize = 1_000_000;

                for _ in 0..ITER {
                    let value = r.random_range(0..128);
                    assert_eq!(big.write_gamma(value)?, len_gamma(value));
                    let value = r.random_range(0..128);
                    assert_eq!(little.write_gamma(value)?, len_gamma(value));
                    let value = r.random_range(0..128);
                    assert_eq!(big.write_gamma(value)?, len_gamma(value));
                    let value = r.random_range(0..128);
                    assert_eq!(little.write_gamma(value)?, len_gamma(value));
                    let value = r.random_range(0..128);
                    assert_eq!(big.write_delta(value)?, len_delta(value));
                    let value = r.random_range(0..128);
                    assert_eq!(little.write_delta(value)?, len_delta(value));
                    let value = r.random_range(0..128);
                    assert_eq!(big.write_delta(value)?, len_delta(value));
                    let value = r.random_range(0..128);
                    assert_eq!(little.write_delta(value)?, len_delta(value));
                    let n_bits = r.random_range(0..=64);
                    if n_bits == 0 {
                        big.write_bits(0, 0)?;
                    } else {
                        big.write_bits(r.random::<u64>() & u64::MAX >> 64 - n_bits, n_bits)?;
                    }
                    let n_bits = r.random_range(0..=64);
                    if n_bits == 0 {
                        little.write_bits(0, 0)?;
                    } else {
                        little.write_bits(r.random::<u64>() & u64::MAX >> 64 - n_bits, n_bits)?;
                    }
                    let value = r.random_range(0..128);
                    assert_eq!(big.write_unary(value)?, value as usize + 1);
                    let value = r.random_range(0..128);
                    assert_eq!(little.write_unary(value)?, value as usize + 1);
                }

                drop(big);
                drop(little);

                type ReadWord = u16;
                #[allow(clippy::size_of_in_element_count)] // false positive
                let be_trans: &[ReadWord] = unsafe {
                    core::slice::from_raw_parts(
                        buffer_be.as_ptr() as *const ReadWord,
                        buffer_be.len()
                            * (core::mem::size_of::<$word>() / core::mem::size_of::<ReadWord>()),
                    )
                };
                #[allow(clippy::size_of_in_element_count)] // false positive
                let le_trans: &[ReadWord] = unsafe {
                    core::slice::from_raw_parts(
                        buffer_le.as_ptr() as *const ReadWord,
                        buffer_le.len()
                            * (core::mem::size_of::<$word>() / core::mem::size_of::<ReadWord>()),
                    )
                };

                let mut big_buff = BufBitReader::<BE, _>::new(MemWordReader::new_inf(be_trans));
                let mut little_buff = BufBitReader::<LE, _>::new(MemWordReader::new_inf(le_trans));

                let mut r = SmallRng::seed_from_u64(0);

                for _ in 0..ITER {
                    assert_eq!(big_buff.read_gamma()?, r.random_range(0..128));
                    assert_eq!(little_buff.read_gamma()?, r.random_range(0..128));
                    assert_eq!(big_buff.read_gamma()?, r.random_range(0..128));
                    assert_eq!(little_buff.read_gamma()?, r.random_range(0..128));
                    assert_eq!(big_buff.read_delta()?, r.random_range(0..128));
                    assert_eq!(little_buff.read_delta()?, r.random_range(0..128));
                    assert_eq!(big_buff.read_delta()?, r.random_range(0..128));
                    assert_eq!(little_buff.read_delta()?, r.random_range(0..128));
                    let n_bits = r.random_range(0..=64);
                    if n_bits == 0 {
                        assert_eq!(big_buff.read_bits(0)?, 0);
                    } else {
                        assert_eq!(
                            big_buff.read_bits(n_bits)?,
                            r.random::<u64>() & u64::MAX >> 64 - n_bits
                        );
                    }
                    let n_bits = r.random_range(0..=64);
                    if n_bits == 0 {
                        assert_eq!(little_buff.read_bits(0)?, 0);
                    } else {
                        assert_eq!(
                            little_buff.read_bits(n_bits)?,
                            r.random::<u64>() & u64::MAX >> 64 - n_bits
                        );
                    }

                    assert_eq!(big_buff.read_unary()?, r.random_range(0..128));
                    assert_eq!(little_buff.read_unary()?, r.random_range(0..128));
                }

                Ok(())
            }
        };
    }

    test_buf_bit_writer!(test_u128, u128);
    test_buf_bit_writer!(test_u64, u64);
    test_buf_bit_writer!(test_u32, u32);

    test_buf_bit_writer!(test_u16, u16);
    test_buf_bit_writer!(test_usize, usize);
}
