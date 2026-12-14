/*
 * SPDX-FileCopyrightText: 2026 Sebastiano Vigna
 *
 * SPDX-License-Identifier: Apache-2.0 OR LGPL-2.1-or-later
 */

//! Tests for the flush performed when a [`BufBitWriter`] is dropped.

use dsi_bitstream::prelude::*;
use std::io;

/// A backend whose writes always fail, as on a full disk.
struct FailingWordWriter;

impl WordWrite for FailingWordWriter {
    type Error = io::Error;
    type Word = u64;

    fn write_word(&mut self, _word: u64) -> Result<(), io::Error> {
        Err(io::Error::other("write failed"))
    }

    fn flush(&mut self) -> Result<(), io::Error> {
        Err(io::Error::other("flush failed"))
    }
}

/// Checks that dropping a writer with buffered bits does not panic when the
/// backend fails: the error of the flush is ignored, as in
/// [`std::io::BufWriter`].
#[test]
fn test_drop_ignores_flush_errors() {
    let mut writer = BufBitWriter::<BE, _>::new(FailingWordWriter);
    writer.write_bits(5, 3).unwrap();
    drop(writer);
    let mut writer = BufBitWriter::<LE, _>::new(FailingWordWriter);
    writer.write_bits(5, 3).unwrap();
    drop(writer);
}

/// Checks that a writer dropped while a panic unwinds, with a failing
/// backend, lets the original panic reach the caller instead of aborting the
/// process.
#[test]
fn test_drop_while_unwinding() {
    let result = std::panic::catch_unwind(|| {
        let mut writer = BufBitWriter::<BE, _>::new(FailingWordWriter);
        writer.write_bits(5, 3).unwrap();
        panic!("original panic");
    });
    let payload = result.expect_err("the closure panics");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"original panic"));
}
