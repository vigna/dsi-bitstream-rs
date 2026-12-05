#![no_main]
use dsi_bitstream::fuzz::vbyte_grouped::*;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: FuzzCase| harness(data));
