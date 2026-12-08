// SPDX-License-Identifier: Apache-2.0 OR MIT
#![cfg(feature = "alloc")]

//! Codes written with a single call to `write_bits` when shorter than 64 bits
//! (ζ codes without a table, Golomb codes with `write_golomb_param::<true>`) or
//! of at most eight bytes (vbyte codes) against an independent bit-by-bit
//! reference, on both sides of the limit.

use dsi_bitstream::codes::zeta::ZetaWriteParam;
use dsi_bitstream::prelude::*;

// Describe the stream one field at a time, in consumption order. In particular,
// no reference codeword is restricted to the width of a machine word.
struct Bits {
    stream: Vec<bool>,
    little: bool,
}

impl Bits {
    fn new<E: Endianness>() -> Self {
        Self {
            stream: Vec::new(),
            little: E::IS_LITTLE,
        }
    }

    fn field(&mut self, n: u64, width: u32) {
        for i in 0..width {
            let shift = if self.little { i } else { width - 1 - i };
            self.stream.push(n >> shift & 1 != 0);
        }
    }

    fn unary(&mut self, n: u64) {
        self.stream.extend((0..n).map(|_| false));
        self.stream.push(true);
    }

    fn minimal(&mut self, n: u64, bound: u64) {
        let width = bound.ilog2();
        // Compute the number of short codes without wrapping at 2^64.
        let short = (2_u128 << width) - u128::from(bound);
        if u128::from(n) < short {
            self.field(n, width);
        } else {
            let long = u64::try_from(u128::from(n) + short).unwrap();
            self.field(long >> 1, width);
            self.field(long, 1);
        }
    }

    fn bytes(mut self, word_bits: usize) -> Vec<u8> {
        self.stream
            .resize(self.stream.len().next_multiple_of(word_bits), false);
        self.stream
            .chunks_exact(8)
            .map(|byte| {
                let mut value = 0;
                for (i, &bit) in byte.iter().enumerate() {
                    value |= u8::from(bit) << if self.little { i } else { 7 - i };
                }
                value
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug)]
enum Code {
    Zeta(u8),
    Zeta3(bool),
    /// Written with `write_golomb_param::<true>`.
    Golomb(u64),
    #[cfg(feature = "std")]
    VByteBe,
    #[cfg(feature = "std")]
    VByteLe,
}

impl Code {
    fn reference(self, n: u64, bits: &mut Bits) {
        match self {
            Self::Zeta(_) | Self::Zeta3(_) => {
                let k = if let Self::Zeta(k) = self {
                    u32::from(k)
                } else {
                    3
                };
                let h = (n + 1).ilog2() / k;
                let base = 1 << (h * k);
                bits.unary(u64::from(h));
                bits.minimal(n + 1 - base, (base << k) - base);
            }
            Self::Golomb(b) => {
                bits.unary(n / b);
                bits.minimal(n % b, b);
            }
            #[cfg(feature = "std")]
            Self::VByteBe | Self::VByteLe => {
                let mut bytes = Vec::new();
                if matches!(self, Self::VByteBe) {
                    vbyte_write_be(n, &mut bytes).unwrap();
                } else {
                    vbyte_write_le(n, &mut bytes).unwrap();
                }
                for byte in bytes {
                    bits.field(u64::from(byte), 8);
                }
            }
        }
    }

    fn write<E: Endianness, W: ZetaWriteParam<E>>(
        self,
        w: &mut W,
        n: u64,
    ) -> Result<usize, W::Error> {
        match self {
            Self::Zeta(k) => w.write_zeta_param(n, usize::from(k)),
            Self::Zeta3(false) => w.write_zeta3_param::<false>(n),
            Self::Zeta3(true) => w.write_zeta3_param::<true>(n),
            Self::Golomb(b) => w.write_golomb_param::<true>(n, b),
            #[cfg(feature = "std")]
            Self::VByteBe => w.write_vbyte_be(n),
            #[cfg(feature = "std")]
            Self::VByteLe => w.write_vbyte_le(n),
        }
    }
}

fn cases(mut check: impl FnMut(Code, u64)) {
    use Code::*;
    // Test a small value, both sides of the limit, and a nonuniform payload on
    // each side (zero/one runs can mask ordering bugs).
    let mut boundary = |code, first: u64| {
        for n in [5, first / 3, first - 1, first, first + 1, first + first / 3] {
            check(code, n);
        }
    };
    for table in [false, true] {
        boundary(Zeta3(table), (1 << 46) - 1);
    }
    for (k, zeta) in [(1, 32), (2, 42), (3, 46), (4, 48)] {
        boundary(Zeta(k), (1 << zeta) - 1);
    }
    #[cfg(feature = "std")]
    for code in [VByteBe, VByteLe] {
        let first_nine = (1..=8).map(|i| 1_u64 << (7 * i)).sum();
        boundary(code, first_nine);
    }
    // Every remainder around the limit on the quotient.
    for b in [1_u64, 2, 3, 4, 5, 7, 8, 9, 10] {
        for q in 59..=64 {
            for r in 0..b {
                check(Golomb(b), q * b + r);
            }
        }
    }
    // Moduli of 2^62 and above, for which the limit of the minimal binary
    // code wraps around, and a long remainder codeword ends at bit 62.
    for b in [
        (1 << 32) + 1,
        (1 << 62) + 1,
        (1 << 63) - 1,
        1 << 63,
        (1 << 63) + 1,
        u64::MAX,
    ] {
        for n in [0, 1, b / 2, b - 2, b - 1] {
            check(Golomb(b), n);
        }
    }
}

#[test]
fn exact_bytes_and_lengths() {
    macro_rules! run {
        ($E:ty, $W:ty) => {
            cases(|code, n| {
                for offset in [0, 1, 7, 15, 16, 31, 32, 63] {
                    let prefix = 0x6da9_b7c5_831f_02ed & ((1_u64 << offset) - 1);
                    let mut reference = Bits::new::<$E>();
                    reference.field(prefix, offset);
                    code.reference(n, &mut reference);
                    let offset_bits = usize::try_from(offset).unwrap();
                    let len = reference.stream.len() - offset_bits;
                    let mut words = Vec::<$W>::new();
                    let mut w = BufBitWriter::<$E, _>::new(MemWordWriterVec::new(&mut words));
                    w.write_bits(prefix, offset_bits).unwrap();
                    assert_eq!(
                        code.write::<$E, _>(&mut w, n).unwrap(),
                        len,
                        "{code:?}({n})"
                    );
                    drop(w);
                    let bytes: Vec<_> = words.into_iter().flat_map(<$W>::to_ne_bytes).collect();
                    assert_eq!(
                        bytes,
                        reference.bytes(8 * size_of::<$W>()),
                        "{} {} {code:?}({n}) at {offset}",
                        stringify!($E),
                        stringify!($W)
                    );
                }
            });
        };
    }
    run!(BE, u16);
    run!(BE, u32);
    run!(BE, u64);
    run!(LE, u16);
    run!(LE, u32);
    run!(LE, u64);
}

#[derive(Debug, PartialEq)]
enum Call {
    Bits(usize),
    Unary(u64),
}

#[derive(Default)]
struct Recorder {
    calls: Vec<Call>,
}

impl<E: Endianness> BitWrite<E> for Recorder {
    type Error = core::convert::Infallible;

    fn write_bits(&mut self, _: u64, width: usize) -> Result<usize, Self::Error> {
        self.calls.push(Call::Bits(width));
        Ok(width)
    }

    fn write_unary(&mut self, n: u64) -> Result<usize, Self::Error> {
        self.calls.push(Call::Unary(n));
        Ok(usize::try_from(n + 1).unwrap())
    }

    fn flush(&mut self) -> Result<usize, Self::Error> {
        Ok(0)
    }
}

fn check_calls<E: Endianness>(code: Code, n: u64)
where
    Recorder: BitWrite<E, Error = core::convert::Infallible> + ZetaWriteParam<E>,
{
    let mut w = Recorder::default();
    let Ok(written) = code.write::<E, _>(&mut w, n);
    let mut reference = Bits::new::<E>();
    code.reference(n, &mut reference);
    let len = reference.stream.len();
    assert_eq!(written, len, "{code:?}({n})");
    match code {
        #[cfg(feature = "std")]
        Code::VByteBe | Code::VByteLe
            if len > 64 || (matches!(code, Code::VByteLe) && !E::IS_LITTLE) =>
        {
            assert_eq!(w.calls.len(), len / 8);
            assert!(w.calls.iter().all(|c| *c == Call::Bits(8)));
        }
        #[cfg(feature = "std")]
        Code::VByteBe | Code::VByteLe => assert_eq!(w.calls, [Call::Bits(len)]),
        _ if len < 64 => assert_eq!(w.calls, [Call::Bits(len)], "{code:?}({n})"),
        // A unary code followed by a minimal binary code in one or two parts.
        _ => {
            assert!(matches!(w.calls[0], Call::Unary(_)), "{code:?}({n})");
            assert!(matches!(w.calls.len(), 2 | 3), "{code:?}({n})");
        }
    }
}

#[test]
fn primitive_calls_at_the_limit() {
    cases(check_calls::<BE>);
    cases(check_calls::<LE>);
}
