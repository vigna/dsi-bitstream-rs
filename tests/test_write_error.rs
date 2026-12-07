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
