#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let path = std::env::temp_dir().join(format!("cadio-fuzz-step-{}.stp", std::process::id()));
    if std::fs::write(&path, data).is_ok() {
        let _ = cadio_exchange::read_step(&path);
        let _ = cadio_exchange::read_assembly(&path);
    }
});
