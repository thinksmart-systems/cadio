//! The P0 gate: what a person reads about a capability the kernel cannot do is the kernel's
//! own sentence, and no control offers one.

use serde_json::Value;

use cadio_app::session::driver::Driver;

fn answer(driver: &mut Driver, request: &str) -> Value {
    serde_json::from_str(&driver.request(request)).expect("a response is JSON")
}

/// The matrix's own unsupported sentences, in the matrix's own order.
fn matrix_refusals() -> Vec<String> {
    cadio_kernel::matrix()
        .into_iter()
        .filter_map(|(capability, support)| match support {
            cadio_kernel::Support::Unsupported(reason) => {
                Some(format!("{}: {reason}", capability.label()))
            }
            cadio_kernel::Support::Supported(_) => None,
        })
        .collect()
}

#[test]
fn the_report_quotes_the_matrix_word_for_word() {
    let mut driver = Driver::new();
    // Static kernel capabilities live in `observe.capabilities`, keeping `observe.report` compact.
    let report = answer(&mut driver, r#"{"id":"observe.report","params":{}}"#);
    assert!(report["result"].get("claims").is_none());
    assert!(report["result"].get("refusals").is_none());
    assert!(report["result"].get("evidence").is_none());

    let caps = answer(&mut driver, r#"{"id":"observe.capabilities","params":{}}"#);
    assert!(
        caps["result"]["evidence"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "observe.capabilities states evidence level"
    );
    let refusals: Vec<String> = caps["result"]["refusals"]
        .as_array()
        .expect("observe.capabilities carries refusals")
        .iter()
        .map(|value| value.as_str().unwrap_or_default().to_string())
        .collect();

    let matrix = cadio_kernel::matrix();
    assert!(!matrix.is_empty(), "the capability matrix is non-empty");
    let expected = matrix_refusals();
    assert_eq!(
        refusals, expected,
        "the window repeats the matrix; a paraphrase is a second sentence to keep in step"
    );
    let claims: Vec<String> = caps["result"]["claims"]
        .as_array()
        .expect("observe.capabilities carries claims")
        .iter()
        .map(|value| value.as_str().unwrap_or_default().to_string())
        .collect();
    assert!(!claims.is_empty(), "the report states supported claims");
    for (capability, support) in &matrix {
        if matches!(support, cadio_kernel::Support::Supported(_)) {
            let expected_claim = format!("{}: {}", capability.label(), capability.closure());
            assert!(
                claims.contains(&expected_claim),
                "the report must quote `{}` verbatim",
                capability.label()
            );
        }
    }
}

/// A tile for a capability the kernel has not built would be a control that always refuses, and
/// this project does not ship those: the capability is stated in the report, not offered in the
/// ribbon. If someone adds the tile without the kernel, this fails before a person meets it.
#[test]
fn no_control_offers_a_capability_the_matrix_refuses() {
    let mut driver = Driver::new();
    let list = answer(&mut driver, r#"{"id":"system.commands","params":{}}"#);
    let commands = list["result"]["commands"]
        .as_array()
        .expect("a command list")
        .clone();
    assert!(
        commands.len() > 50,
        "the list is the real surface: {}",
        commands.len()
    );

    for (capability, support) in cadio_kernel::matrix() {
        if matches!(support, cadio_kernel::Support::Supported(_)) {
            continue;
        }
        let label = capability.label().to_lowercase();
        let words: Vec<&str> = match label.as_str() {
            "sweep" => vec!["sweep"],
            "thickness" => vec!["thickness"],
            "extrude a thin wall" => vec!["thin wall"],
            "extrude until geometry" => vec!["until geometry"],
            other => panic!("{other} is refused and this test does not know it"),
        };
        for command in &commands {
            let text = format!(
                "{} {} {}",
                command["id"].as_str().unwrap_or_default(),
                command["label"].as_str().unwrap_or_default(),
                command["short"].as_str().unwrap_or_default()
            )
            .to_lowercase();
            for word in &words {
                assert!(
                    !text.contains(word),
                    "`{}` offers \"{}\", which the kernel refuses: {support:?}",
                    command["id"],
                    word
                );
            }
        }
    }
}
