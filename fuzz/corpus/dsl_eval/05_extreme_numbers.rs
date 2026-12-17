pub fn extreme() -> Part {
    Part::new("extreme")
        .box_feature("b1", mm(1e308), mm(-0.0), mm(0.0))
        .cylinder("c1", 0.0, -5.0)
}
