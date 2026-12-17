pub fn nested() -> Part {
    let x = (((((((((1.0 + 2.0) * 3.0) - 4.0) / 5.0))))));
    Part::new("nested").box_feature("b1", mm(x), mm(x), mm(x))
}
