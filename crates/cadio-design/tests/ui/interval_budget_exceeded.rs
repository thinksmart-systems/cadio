use cadio_design::Interval;

const STACK: Interval = Interval::new(0.50, 0.05)
    .plus(Interval::new(1.20, 0.10))
    .plus(Interval::new(2.00, 0.08))
    .plus(Interval::new(2.60, 0.07));

const _: () = assert!(STACK.within(6.30), "the worst case fits the budget");

fn main() {}
