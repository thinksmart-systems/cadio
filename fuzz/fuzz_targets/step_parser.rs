#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let _ = cadio_exchange::step::parse_step_with_report(&text);
    let _ = cadio_exchange::step::parse_assembly(&text);
    let _ = cadio_exchange::step::parse_assembly_with_report(&text);
});
