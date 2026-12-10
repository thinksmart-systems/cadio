#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(source) = std::str::from_utf8(data) {
        let _ = cadio_design::tokenize_rust_dsl(source);
        let _ = cadio_design::eval_rust_dsl(source);
    }
});
