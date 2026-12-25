#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = cadio_exchange::threemf::read_3mf_bytes(data);
});
