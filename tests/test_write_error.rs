// SPDX-License-Identifier: Apache-2.0 OR MIT

use dsi_bitstream::prelude::*;

#[test]
fn multiword_write_error() {
    macro_rules! check {
        ($endian:ty, $expected:expr) => {{
            // No word was accepted: the six original bits still need flushing.
            let mut writer = BufBitWriter::<$endian, _>::new(MemWordWriterSlice::<u16, _>::new([]));
            writer.write_bits(0b101101, 6).unwrap();
            assert!(writer.write_bits(0x0123_4567, 32).is_err());
            assert!(writer.into_inner().is_err());

            // The first word was accepted: it must not be retried on flush.
            let mut writer = BufBitWriter::<$endian, _>::new(MemWordWriterSlice::new([0_u16]));
            writer.write_bits(0b101101, 6).unwrap();
            assert!(writer.write_bits(0x0123_4567, 32).is_err());
            assert_eq!(writer.into_inner().unwrap().into_inner(), [$expected]);
        }};
    }
    check!(BE, ((0b101101_u16 << 10) | 0b0000000100).to_be());
    check!(LE, (0b101101_u16 | (0x4567_u16 << 6)).to_le());
}

/// A packed write that fails after the backend accepted its first word leaves
/// the writer in a state that can be finalized, and is not counted.
#[test]
fn finalize_after_packed_write_error() {
    macro_rules! check {
        ($endian:ty, $w:ident, $($write:expr),+ $(,)?) => {$(
            // Six buffered bits and one u16 of space force the failure to
            // occur after the first word of the packed call has been accepted.
            for recover in [true, false] {
                let mut data = [0_u16];
                let writer = BufBitWriter::<$endian, _>::new(MemWordWriterSlice::new(&mut data));
                let mut $w = CountBitWriter::<_, _, false>::new(writer);
                $w.write_bits(0b101101, 6).unwrap();
                let result = $write;
                let count = $w.bits_written;
                let writer = $w.into_inner();
                if recover {
                    writer.into_inner().unwrap();
                } else {
                    drop(writer);
                }
                assert!(matches!(result, Err(WordError::UnexpectedEof { word_pos: 1 })));
                assert_eq!(count, 6);
                let prefix = if <$endian>::IS_LITTLE {
                    u16::from_le(data[0]) & 63
                } else {
                    u16::from_be(data[0]) >> 10
                };
                assert_eq!(prefix, 0b101101);
            }
        )+};
    }
    check!(
        BE,
        w,
        w.write_zeta(1 << 24, 3),
        w.write_golomb_param::<true>(100, 3),
        w.write_vbyte_be(1 << 28),
    );
    check!(
        LE,
        w,
        w.write_zeta(1 << 24, 3),
        w.write_golomb_param::<true>(100, 3),
        w.write_vbyte_be(1 << 28),
        w.write_vbyte_le(1 << 28),
    );
}
