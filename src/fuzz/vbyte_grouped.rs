/*
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 */

use crate::prelude::*;
use arbitrary::Arbitrary;

#[derive(Arbitrary, Debug)]
pub struct FuzzCase {
    prefix_bits: u8,
    values: [u64; 2],
}

pub fn harness(data: FuzzCase) {
    let prefix_bits = data.prefix_bits % 64;
    macro_rules! check {
        ($E:ty) => {{
            // At most 63 prefix bits followed by two 80-bit codes.
            let mut words = [0u64; 4];
            {
                let mut writer = BufBitWriter::<$E, _>::new(MemWordWriterSlice::new(&mut words));
                writer.write_bits(0, usize::from(prefix_bits)).unwrap();
                for value in data.values {
                    let written = writer.write_vbyte_grouped(value).unwrap();
                    assert_eq!(written, bit_len_vbyte(value));
                }
                writer.flush().unwrap();
            }

            let mut plain = BitReader::<$E, _>::new(MemWordReader::new(&words));
            let mut buffered = BufBitReader::<$E, _>::new(MemWordReader::new(&words));
            assert_eq!(plain.read_bits(usize::from(prefix_bits)).unwrap(), 0);
            assert_eq!(buffered.read_bits(usize::from(prefix_bits)).unwrap(), 0);
            let mut end = u64::from(prefix_bits);
            for value in data.values {
                end += u64::try_from(bit_len_vbyte(value)).unwrap();
                assert_eq!(plain.read_vbyte_grouped().unwrap(), value);
                assert_eq!(buffered.read_vbyte_grouped().unwrap(), value);
                assert_eq!(plain.bit_pos().unwrap(), end);
                assert_eq!(buffered.bit_pos().unwrap(), end);
            }
        }};
    }
    check!(BE);
    check!(LE);
}
