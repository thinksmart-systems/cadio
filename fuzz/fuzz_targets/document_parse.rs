#![no_main]

use std::collections::BTreeMap;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let _ = cadio_model::Document::parse(&text);
    let _ = cadio_model::expression::evaluate_expression(&text, &BTreeMap::new());
});
