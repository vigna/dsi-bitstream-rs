/*
 * SPDX-FileCopyrightText: 2023 Tommaso Fontana
 * SPDX-FileCopyrightText: 2023 Inria
 * SPDX-FileCopyrightText: 2023 Sebastiano Vigna
 *
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 */
#![cfg(feature = "alloc")]

use core::fmt;

use dsi_bitstream::dispatch::{CodeLen, CodesRead, CodesWrite, MinimalBinary};
use dsi_bitstream::prelude::*;

type BW<'a, E> = BufBitWriter<E, MemWordWriterVec<u64, &'a mut Vec<u64>>>;
type BR<'a, E> = BufBitReader<E, MemWordReader<u32, &'a [u32], true>>;

#[test]
fn test_codes() -> Result<(), Box<dyn core::error::Error>> {
    test_codes_endianness::<LE>()?;
    test_codes_endianness::<BE>()?;
    Ok(())
}

fn test_codes_endianness<E: Endianness>() -> Result<(), Box<dyn core::error::Error>>
where
    for<'a> BW<'a, E>: CodesWrite<E>,
    for<'a> BR<'a, E>: CodesRead<E>,
{
    test_vals_codes(
        [
            (0, MinimalBinary(1)),
            (0, MinimalBinary(2)),
            (1, MinimalBinary(2)),
            (0, MinimalBinary(3)),
            (1, MinimalBinary(3)),
            (2, MinimalBinary(3)),
            (0, MinimalBinary(u64::MAX)),
            (1, MinimalBinary(u64::MAX)),
            (u64::MAX / 2 - 1, MinimalBinary(u64::MAX)),
            (u64::MAX / 2, MinimalBinary(u64::MAX)),
            (u64::MAX / 2 + 1, MinimalBinary(u64::MAX)),
            (u64::MAX - 1, MinimalBinary(u64::MAX)),
        ]
        .as_mut_slice(),
    )?;

    // Codes that handle u64::MAX - 1
    let mut codes = vec![
        Codes::Gamma,
        Codes::Delta,
        Codes::Omega,
        Codes::VByteBe,
        Codes::VByteLe,
    ];
    for i in 0..10_usize {
        codes.push(Codes::Pi(i));
        codes.push(Codes::ExpGolomb(i));
    }
    for i in 1..10_usize {
        codes.push(Codes::Zeta(i));
    }
    // Powers of two and the two values below them cover, for every code, the
    // longest codewords written with a single write and the shortest ones
    // written in parts.
    let vals = (0..64)
        .map(|i| 1 << i)
        .chain((2..64).flat_map(|i| [(1 << i) - 1, (1 << i) - 2]))
        .chain(0..1024)
        .chain([u64::MAX - 1])
        .collect::<Vec<_>>();
    for code in codes {
        test_code_with_vals(code, &vals)?;
    }

    for k in 1..3 {
        test_code_with_vals(Codes::ExpGolomb(k), &[u64::MAX])?;
    }

    test_code_with_vals(Codes::VByteBe, &[u64::MAX])?;
    test_code_with_vals(Codes::VByteLe, &[u64::MAX])?;

    // codes that would generate code words too big to be handled for
    // u64::MAX - 1
    let mut sparse_codes = vec![Codes::Unary];
    for i in 0..10 {
        sparse_codes.push(Codes::Rice(i));
    }
    for i in 1..10 {
        sparse_codes.push(Codes::Golomb(i));
    }
    let vals = (0..1024).collect::<Vec<_>>();
    for code in sparse_codes {
        test_code_with_vals(code, &vals)?;
    }

    test_vals_codes(
        [
            (0, Codes::Golomb(u64::MAX)),
            (u64::MAX / 2, Codes::Golomb(u64::MAX)),
            (u64::MAX, Codes::Golomb(u64::MAX)),
            (0, Codes::Rice(63)),
            (u64::MAX / 2, Codes::Rice(63)),
            (u64::MAX, Codes::Rice(63)),
        ]
        .as_mut_slice(),
    )?;

    Ok(())
}

fn test_code_with_vals<E: Endianness>(
    code: Codes,
    vals: &[u64],
) -> Result<(), Box<dyn core::error::Error>>
where
    for<'a> BW<'a, E>: CodesWrite<E>,
    for<'a> BR<'a, E>: CodesRead<E>,
{
    dbg!(code);

    let mut v = vals.iter().map(|&v| (v, code)).collect::<Vec<_>>();
    test_vals_codes(v.as_mut_slice())
}

fn test_vals_codes<E: Endianness>(
    val_codes: &mut [(
        u64,
        impl DynamicCodeRead
        + DynamicCodeWrite
        + for<'a> StaticCodeRead<E, BR<'a, E>>
        + for<'b> StaticCodeWrite<E, BW<'b, E>>
        + CodeLen
        + fmt::Debug,
    )],
) -> Result<(), Box<dyn core::error::Error>>
where
    for<'a> BW<'a, E>: CodesWrite<E>,
    for<'a> BR<'a, E>: CodesRead<E>,
{
    let mut buffer_dynamic = Vec::<u64>::new();
    let mut buffer_static = Vec::<u64>::new();
    let mut write_dynamic = BufBitWriter::<E, _>::new(MemWordWriterVec::new(&mut buffer_dynamic));
    let mut write_static = BufBitWriter::<E, _>::new(MemWordWriterVec::new(&mut buffer_static));

    for (val, code) in val_codes.iter_mut() {
        let len = DynamicCodeWrite::write(code, &mut write_dynamic, *val)?;
        assert_eq!(len, code.len(*val));
        let len = StaticCodeWrite::write(code, &mut write_static, *val)?;
        assert_eq!(len, code.len(*val));
    }

    drop(write_dynamic);
    drop(write_static);
    let slice_dynamic = unsafe { buffer_dynamic.as_slice().align_to::<u32>().1 };
    let slice_static = unsafe { buffer_static.as_slice().align_to::<u32>().1 };

    let mut read_dynamic = BufBitReader::<E, _>::new(MemWordReader::new_inf(slice_dynamic));
    let mut read_static = BufBitReader::<E, _>::new(MemWordReader::new_inf(slice_static));

    for (val, code) in val_codes.iter_mut() {
        let value = DynamicCodeRead::read(code, &mut read_dynamic)?;
        assert_eq!(value, *val);
        let value = StaticCodeRead::read(code, &mut read_static)?;
        assert_eq!(value, *val);
    }

    Ok(())
}

/// Checks that a ζ code ending exactly at the end of the stream is read
/// correctly from a strict backend: the decoder reads the optional last bit
/// of the minimal binary code with a read of zero or one bits, and a read of
/// zero bits must not access the backend.
///
/// The second list contains the read words that are large enough for the
/// decoding table of ζ₃.
macro_rules! test_zeta_end_of_stream {
    ($E:ty, [$($W:ty),*], [$($T:ty),*]) => {
        for k in 1..=10_usize {
            let mut values = vec![u64::MAX - 1, u64::MAX / 2, u64::MAX / 2 - 1];
            for h in 0..=3 {
                let l = 1_u64 << (h * k);
                // The first and the last value with a shorter codeword, and
                // the value that follows
                values.extend([l - 1, 2 * l - 2, 2 * l - 1]);
            }
            for value in values {
                let len = len_zeta(value, k);
                // Zeros before the code, so that it ends at the end of a word
                // of any size
                let pad = (64 - len % 64) % 64;
                let mut data = Vec::<u64>::new();
                let mut writer = BufBitWriter::<$E, _>::new(MemWordWriterVec::new(&mut data));
                if pad != 0 {
                    writer.write_bits(0, pad)?;
                }
                assert_eq!(writer.write_zeta(value, k)?, len);
                drop(writer);
                assert_eq!(data.len() * 64, pad + len);
                $(
                    let words = unsafe { data.as_slice().align_to::<$W>().1 };
                    let mut reader = BufBitReader::<$E, _>::new(MemWordReader::new(words));
                    reader.read_bits(pad)?;
                    assert_eq!(reader.read_zeta(k)?, value, "k = {k}");
                    assert!(reader.read_bits(1).is_err());
                )*
                if k == 3 {
                    $(
                        let words = unsafe { data.as_slice().align_to::<$T>().1 };
                        let mut reader = BufBitReader::<$E, _>::new(MemWordReader::new(words));
                        reader.read_bits(pad)?;
                        assert_eq!(reader.read_zeta3()?, value);
                        assert!(reader.read_bits(1).is_err());
                    )*
                }
            }
        }
    };
}

#[test]
fn test_zeta_end_of_stream() -> Result<(), Box<dyn core::error::Error>> {
    test_zeta_end_of_stream!(LE, [u8, u16, u32, u64], [u16, u32, u64]);
    test_zeta_end_of_stream!(BE, [u8, u16, u32, u64], [u16, u32, u64]);
    Ok(())
}
