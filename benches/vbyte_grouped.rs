// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Matched steady-state reads and writes on buffered `u32` words. Select cases
//! with, for example, `cargo bench --bench vbyte_grouped -- 'f75/.*/BE/read'`.
//! Each case processes `common::N` values. Setup, read verification and buffer
//! allocation are untimed; timed writes include flushing the final word.

mod common;

use common::N;
use core::cell::OnceCell;
use core::hint::black_box;
use core::time::Duration;
use criterion::measurement::WallTime;
use criterion::{BenchmarkGroup, Criterion, Throughput, criterion_group, criterion_main};
use dsi_bitstream::prelude::*;
use rand::rngs::SmallRng;
use rand::{RngExt, SeedableRng};

// First value of each complete vbyte length; the final class ends at u64::MAX.
const OFFSETS: [u64; byte_len_vbyte(u64::MAX)] = {
    let mut offsets = [0; byte_len_vbyte(u64::MAX)];
    let mut h = 1;
    while h < offsets.len() {
        offsets[h] = offsets[h - 1] + (1 << (7 * h));
        h += 1;
    }
    offsets
};

/// Draw a length per run with stop probability `num/den`, capped at ten bytes.
/// Draw every value independently and uniformly within its length class.
fn geometric(num: u32, den: u32, run: usize) -> Vec<u64> {
    let mut rng = SmallRng::seed_from_u64(42);
    let mut values = Vec::with_capacity(N);
    while values.len() < N {
        let mut h = 0;
        while h + 1 < OFFSETS.len() && !rng.random_ratio(num, den) {
            h += 1;
        }
        let first = OFFSETS[h];
        let last = OFFSETS.get(h + 1).map_or(u64::MAX, |&next| next - 1);
        for _ in 0..run.min(N - values.len()) {
            values.push(rng.random_range(first..=last));
        }
    }
    values
}

type Reader<'a, E> = BufBitReader<E, MemWordReader<u32, &'a [u32]>>;
type Writer<'a, E> = BufBitWriter<E, MemWordWriterSlice<u32, &'a mut [u32]>>;

/// Concatenates the low seven bits of four bytes, lowest byte first.
#[inline(always)]
fn pack_blocks(bytes: u32) -> u64 {
    let pairs = (bytes & 0x007f_007f) | ((bytes >> 1) & 0x3f80_3f80);
    u64::from((pairs & 0x3fff) | ((pairs >> 2) & 0x0fff_c000))
}

/// Optimistic same-wire throughput bounds: the fixed-window reader peeks one
/// word; the hybrid first tries the stock one-byte branch and peeks only on
/// continuation. `BIG` selects the byte order of the *code*, not the stream.
/// Both assume the whole peek window is available, even past the final code.
/// A streaming-safe buffered-only decoder must check availability (and fall
/// back when short): a public `peek_bits` may refill and block on a stream.
#[inline(always)]
fn read_window<E: Endianness, const BIG: bool, const HYBRID: bool>(r: &mut Reader<'_, E>) -> u64
where
    for<'a> Reader<'a, E>: BitRead<E, PeekWord = u64>,
{
    let mut payload = 0;
    if HYBRID {
        let first = r.read_bits(8).unwrap();
        if first < 0x80 {
            return first;
        }
        payload = first & 0x7f;
    }
    let mut h = usize::from(HYBRID); // Bytes already consumed.
    let width = Reader::<E>::PEEK_BITS;
    assert_eq!(width, 32); // u32 read words guarantee exactly four peekable bytes.
    let peek = u32::try_from(r.peek_bits(width).unwrap()).unwrap();
    let bytes = if E::IS_BIG { peek.swap_bytes() } else { peek };
    let ends = !bytes & 0x8080_8080;
    if ends != 0 {
        let count = usize::try_from(ends.trailing_zeros() / 8 + 1).unwrap();
        let shift = width - 8 * count;
        let code = if BIG {
            bytes.swap_bytes() >> shift
        } else {
            bytes & (u32::MAX >> shift)
        };
        let blocks = pack_blocks(code);
        r.skip_bits_after_peek(8 * count);
        payload = if BIG {
            (payload << (7 * count)) | blocks
        } else {
            payload | (blocks << (7 * h))
        };
        return OFFSETS[h + count - 1] + payload;
    }
    // The peek consumed nothing. Resume the byte loop after any hybrid prefix.
    loop {
        let byte = r.read_bits(8).unwrap();
        let block = byte & 0x7f;
        payload = if BIG {
            (payload << 7) | block
        } else {
            payload | (block << (7 * h))
        };
        if byte < 0x80 {
            return OFFSETS[h] + payload;
        }
        h += 1;
    }
}

fn bench_read<'a, E: Endianness>(
    group: &mut BenchmarkGroup<'_, WallTime>,
    id: String,
    values: &[u64],
    encoded: impl Fn() -> &'a [u32],
    read: impl Fn(&mut Reader<'a, E>) -> u64,
) {
    let mut verified = false;
    group.bench_function(id, |b| {
        let words = encoded();
        let new_reader = || Reader::new(MemWordReader::new(words));
        if !verified {
            let mut reader = new_reader();
            for &expected in values {
                assert_eq!(read(&mut reader), expected);
            }
            verified = true;
        }
        b.iter(|| {
            let mut reader = new_reader();
            for _ in values {
                black_box(read(&mut reader));
            }
        });
    });
}

fn bench_stream<E: Endianness>(
    group: &mut BenchmarkGroup<'_, WallTime>,
    values: &[u64],
    num_words: usize,
) where
    for<'a> Reader<'a, E>: BitRead<E, PeekWord = u64>,
    for<'a> Writer<'a, E>: BitWrite<E>,
{
    let endian = if E::IS_BIG { "BE" } else { "LE" };
    macro_rules! wire {
        ($code:literal, $write:ident, $read:ident $(, $big:literal)?) => {{
            let encode = |words: &mut [u32]| {
                let mut writer = Writer::<E>::new(MemWordWriterSlice::new(words));
                for &value in values {
                    writer.$write(value).unwrap();
                }
                // Dropping the writer flushes the last word before encode returns.
            };
            group.bench_function(format!("{}/{endian}/write", $code), |b| {
                let mut words = vec![0; num_words];
                b.iter(|| {
                    encode(&mut words);
                    black_box(words.as_slice());
                });
            });
            // Prepare input only for selected reads. All readers of this wire
            // use these same words, including one word of zero lookahead.
            let encoded = OnceCell::new();
            let words = || {
                encoded.get_or_init(|| {
                    let mut words = vec![0; num_words + 1];
                    encode(&mut words[..num_words]);
                    words
                }).as_slice()
            };
            bench_read::<E>(
                group, format!("{}/{endian}/read", $code), values, words,
                |r| r.$read().unwrap(),
            );
            $(
                bench_read::<E>(
                    group, format!("{}_window/{endian}/read", $code), values, words,
                    read_window::<E, $big, false>,
                );
                bench_read::<E>(
                    group, format!("{}_hybrid/{endian}/read", $code), values, words,
                    read_window::<E, $big, true>,
                );
            )?
        }};
    }
    wire!("vbytebe", write_vbyte_be, read_vbyte_be, true);
    wire!("vbytele", write_vbyte_le, read_vbyte_le, false);
    wire!("vbytegrouped", write_vbyte_grouped, read_vbyte_grouped);
}

fn bench_distribution(c: &mut Criterion, name: &str, values: &[u64]) {
    let num_bytes: usize = values.iter().map(|&v| byte_len_vbyte(v)).sum();
    let mut group = c.benchmark_group(format!("vbyte_grouped/{name}"));
    group.throughput(Throughput::Elements(u64::try_from(values.len()).unwrap()));
    bench_stream::<BE>(&mut group, values, num_bytes.div_ceil(4));
    bench_stream::<LE>(&mut group, values, num_bytes.div_ceil(4));
    group.finish();
}

fn bench_vbyte_grouped(c: &mut Criterion) {
    #[cfg(target_os = "linux")]
    common::utils::pin_to_core(2);

    for (name, num, den) in [
        ("f50", 1, 2),
        ("f75", 3, 4),
        ("f90", 9, 10),
        ("f99", 99, 100),
    ] {
        let mut values = geometric(num, den, 1);
        bench_distribution(c, name, &values);
        if name == "f75" {
            values.sort_by_key(|&v| byte_len_vbyte(v));
            bench_distribution(c, "f75_sorted", &values);
        }
    }
    bench_distribution(c, "f75_runs64", &geometric(3, 4, 64));
    bench_distribution(c, "univ", &common::data::gen_data(bit_len_vbyte, true));
}

criterion_group! {
    name = grouped;
    config = Criterion::default()
        .sample_size(10)
        .warm_up_time(Duration::from_millis(500))
        .measurement_time(Duration::from_secs(1));
    targets = bench_vbyte_grouped
}
criterion_main!(grouped);
