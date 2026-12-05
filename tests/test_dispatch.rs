/*
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 */

//! Behavioral coverage for the hand-maintained code-dispatch matrices: the
//! dynamic `Codes` dispatch (dispatch::codes), the function-pointer tables
//! (dispatch::dynamic: FuncCodeReader/Writer/Len) and the const dispatch
//! (dispatch::static: ConstCode).
//!
//! The dynamic and function-pointer matrices are cross-validated against each
//! other: for each code the two are encoded into separate buffers, the
//! codewords and lengths must be byte-for-byte identical, and each buffer is
//! read back through the other matrix. A wrong arm in either matrix that
//! diverges from the other is therefore caught (a byte mismatch or a wrong
//! decoded value), not hidden by reading each buffer with its own matching arm.
#![cfg(feature = "alloc")]

use dsi_bitstream::dispatch::{
    CodeLen, Codes, CodesReaderFactory, ConstCode, DynamicCodeRead, DynamicCodeWrite,
    FactoryFuncCodeReader, FuncCodeLen, FuncCodeReader, FuncCodeWriter, StaticCodeRead,
    StaticCodeWrite, code_consts,
};
use dsi_bitstream::prelude::*;

// A representative code from every family, including several parameter values
// for the parameterized codes and all VByte variants.
const CODES: &[Codes] = &[
    Codes::Unary,
    Codes::Gamma,
    Codes::Delta,
    Codes::Omega,
    Codes::VByteLe,
    Codes::VByteBe,
    Codes::VByteGrouped,
    Codes::Zeta(1),
    Codes::Zeta(2),
    Codes::Zeta(3),
    Codes::Zeta(6),
    Codes::Pi(0),
    Codes::Pi(1),
    Codes::Pi(3),
    Codes::Golomb(1),
    Codes::Golomb(3),
    Codes::Golomb(7),
    Codes::ExpGolomb(0),
    Codes::ExpGolomb(2),
    Codes::ExpGolomb(5),
    Codes::Rice(0),
    Codes::Rice(3),
    Codes::Rice(7),
];
const VALUES: &[u64] = &[0, 1, 2, 7, 100, 1000, 100_000];

fn encode<E, F>(f: F) -> (usize, Vec<u64>)
where
    E: Endianness,
    BufBitWriter<E, MemWordWriterVec<u64, Vec<u64>>>: BitWrite<E> + CodesWrite<E>,
    F: FnOnce(&mut BufBitWriter<E, MemWordWriterVec<u64, Vec<u64>>>) -> usize,
{
    let mut w = BufBitWriter::<E, _>::new(MemWordWriterVec::new(Vec::<u64>::new()));
    let bits = f(&mut w);
    (bits, w.into_inner().unwrap().into_inner())
}

fn check_matrix<E: Endianness>()
where
    BufBitWriter<E, MemWordWriterVec<u64, Vec<u64>>>: BitWrite<E> + CodesWrite<E>,
    BufBitReader<E, MemWordReader<u64, Vec<u64>, true>>: BitRead<E> + CodesRead<E>,
{
    for &code in CODES {
        let fr = FuncCodeReader::<E, _>::new(code).unwrap();
        let fw = FuncCodeWriter::<E, _>::new(code).unwrap();
        let fl = FuncCodeLen::new(code).unwrap();
        for &n in VALUES {
            let (bits_dyn, buf_dyn) =
                encode::<E, _>(|w| DynamicCodeWrite::write(&code, w, n).unwrap());
            let (bits_fw, buf_fw) = encode::<E, _>(|w| StaticCodeWrite::write(&fw, w, n).unwrap());

            // The two writer matrices must emit identical codewords and lengths.
            assert_eq!(
                bits_dyn, bits_fw,
                "writer length mismatch for {code:?} n={n}"
            );
            assert_eq!(
                buf_dyn, buf_fw,
                "writer codeword mismatch for {code:?} n={n}"
            );
            assert_eq!(
                bits_dyn,
                code.len(n),
                "Codes::len mismatch for {code:?} n={n}"
            );
            assert_eq!(
                bits_dyn,
                fl.get_func()(n),
                "FuncCodeLen mismatch for {code:?} n={n}"
            );

            // Cross-read: read each buffer with the *other* matrix's reader.
            let mut r_dyn = BufBitReader::<E, _>::new(MemWordReader::new_inf(buf_dyn));
            assert_eq!(
                StaticCodeRead::read(&fr, &mut r_dyn).unwrap(),
                n,
                "FuncCodeReader on dynamic-encoded buffer for {code:?} n={n}"
            );
            let mut r_fw = BufBitReader::<E, _>::new(MemWordReader::new_inf(buf_fw));
            assert_eq!(
                DynamicCodeRead::read(&code, &mut r_fw).unwrap(),
                n,
                "Codes::read on func-encoded buffer for {code:?} n={n}"
            );
        }
    }
}

#[test]
fn test_dispatch_matrix_be() {
    check_matrix::<BE>();
}

#[test]
fn test_dispatch_matrix_le() {
    check_matrix::<LE>();
}

#[test]
fn test_const_code_roundtrips() {
    const N: u64 = 100;
    // One representative const per family; ConstCode delegates through the
    // static-dispatch matrices, so a wrong const->code mapping is caught here.
    macro_rules! rt {
        ($c:expr) => {{
            let code = ConstCode::<{ $c }>;
            let mut w = BufBitWriter::<BE, _>::new(MemWordWriterVec::new(Vec::<u64>::new()));
            let bits = StaticCodeWrite::write(&code, &mut w, N).unwrap();
            let buf = w.into_inner().unwrap().into_inner();
            assert_eq!(bits, code.len(N), "ConstCode len mismatch for const {}", $c);
            let mut r = BufBitReader::<BE, _>::new(MemWordReader::new_inf(buf));
            assert_eq!(
                StaticCodeRead::read(&code, &mut r).unwrap(),
                N,
                "ConstCode roundtrip mismatch for const {}",
                $c
            );
        }};
    }
    rt!(code_consts::UNARY);
    rt!(code_consts::GAMMA);
    rt!(code_consts::DELTA);
    rt!(code_consts::OMEGA);
    rt!(code_consts::VBYTE_BE);
    rt!(code_consts::VBYTE_LE);
    rt!(code_consts::VBYTE_GROUPED);
    rt!(code_consts::ZETA3);
}

struct GroupedStream([u32; 3]);

impl<E: Endianness> CodesReaderFactory<E> for GroupedStream {
    type CodesReader<'a> = BufBitReader<E, MemWordReader<u32, &'a [u32], false>>;

    fn new_reader(&self) -> Self::CodesReader<'_> {
        BufBitReader::new(MemWordReader::new(&self.0[..]))
    }
}

#[test]
fn test_grouped_dispatch_wire_format() {
    // 300 has a 14-bit offset of 172. The ten-byte code has a ten-bit unary
    // prefix, six zero bits, and the 64-bit offset 0x0123_4567_89ab_cdef.
    const VALUES: [u64; 2] = [300, 0x8225_496f_99cc_0e6f];
    const LENGTHS: [usize; 2] = [16, 80];
    let code = Codes::VByteGrouped;
    let fixed = ConstCode::<51>;
    let len = FuncCodeLen::new(code).unwrap();
    assert_eq!(code.to_code_const().unwrap(), 51);
    assert_eq!(Codes::from_code_const(51).unwrap(), code);
    for (n, bits) in VALUES.into_iter().zip(LENGTHS) {
        assert_eq!(code.len(n), bits);
        assert_eq!(fixed.len(n), bits);
        assert_eq!(len.get_func()(n), bits);
    }

    macro_rules! check {
        ($E:ty, $bytes:expr) => {{
            let bytes: [u8; 12] = $bytes;
            let fw = FuncCodeWriter::<$E, _>::new(code).unwrap();
            for words in [
                encode::<$E, _>(|w| VALUES.map(|n| code.write(w, n).unwrap()).into_iter().sum()),
                encode::<$E, _>(|w| VALUES.map(|n| fixed.write(w, n).unwrap()).into_iter().sum()),
                encode::<$E, _>(|w| VALUES.map(|n| fw.write(w, n).unwrap()).into_iter().sum()),
            ] {
                assert_eq!(words.0, 96);
                let output: Vec<_> = words.1.into_iter().flat_map(u64::to_ne_bytes).collect();
                assert_eq!(&output[..12], &bytes);
            }

            let stream = GroupedStream(core::array::from_fn(|i| {
                u32::from_ne_bytes(bytes[i * 4..][..4].try_into().unwrap())
            }));
            let reader = || <GroupedStream as CodesReaderFactory<$E>>::new_reader(&stream);
            let fr = FuncCodeReader::<$E, _>::new(code).unwrap();
            let factory = FactoryFuncCodeReader::<$E, GroupedStream>::new(code).unwrap();
            let (mut r1, mut r2, mut r3, mut r4) = (reader(), reader(), reader(), reader());
            for n in VALUES {
                assert_eq!(code.read(&mut r1).unwrap(), n);
                assert_eq!(fixed.read(&mut r2).unwrap(), n);
                assert_eq!(fr.read(&mut r3).unwrap(), n);
                assert_eq!(factory.get().read(&mut r4).unwrap(), n);
            }
        }};
    }
    check!(
        BE,
        [
            0x40, 0xac, 0x00, 0x40, 1, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef
        ]
    );
    check!(
        LE,
        [
            0xb2, 0x02, 0x00, 0x02, 0xef, 0xcd, 0xab, 0x89, 0x67, 0x45, 0x23, 1
        ]
    );
}
