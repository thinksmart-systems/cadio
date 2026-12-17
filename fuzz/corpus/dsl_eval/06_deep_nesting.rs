pub fn nested() -> Part {
    let x = (((((((((1.0 + 2.0) * 3.0) - 4.0) / 5.0))))));
    Part::new("nested").box_("b1", x + 10.0, x + 10.0, x + 5.0, 1.0)
}
