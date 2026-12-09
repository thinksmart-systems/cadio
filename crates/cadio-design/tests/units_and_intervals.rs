use cadio_design::{Interval, Length, Millimetre, centimetres, inches, mm};

#[test]
fn a_length_carries_its_unit_through_a_conversion() {
    let one_inch = inches(1.0);
    assert_eq!(one_inch.millimetres(), 25.4);
    let in_mm: Length<Millimetre> = one_inch.to();
    assert!(in_mm.is_close(mm(25.4), 1e-12));
    assert_eq!(in_mm.to_string(), "25.4mm");
    assert_eq!(centimetres(2.5).to_string(), "2.5cm");
}

#[test]
fn lengths_join_in_their_own_unit() {
    let total = mm(1.5) + mm(2.0) - mm(0.5);
    assert_eq!(total.value(), 3.0);
}

/// A tolerance stack is arithmetic the compiler checks: glass 0.50 ±0.05, panel 1.20 ±0.10,
/// frame 2.00 ±0.08 and back 2.10 ±0.07 against a 6.30 mm budget.
const STACK: Interval = Interval::new(0.50, 0.05)
    .plus(Interval::new(1.20, 0.10))
    .plus(Interval::new(2.00, 0.08))
    .plus(Interval::new(2.10, 0.07));
const _: () = assert!(STACK.within(6.30), "the worst case fits the budget");

#[test]
fn an_interval_reports_its_worst_case() {
    assert_eq!(STACK.lowest(), 5.50);
    assert!((STACK.highest() - 6.10).abs() < 1e-12);
    assert!(STACK.within(6.10));
    assert!(!STACK.within(6.09));
}

#[test]
fn intervals_overlap_when_they_share_a_value() {
    let declared = Interval::new(0.05, 0.02);
    assert!(declared.overlaps(Interval::new(0.047, 0.001)));
    assert!(!declared.overlaps(Interval::new(0.10, 0.001)));
}
