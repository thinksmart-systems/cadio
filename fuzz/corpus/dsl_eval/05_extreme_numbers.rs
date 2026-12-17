pub fn extreme() -> Part {
    Part::new("extreme")
        .box_("b1", 1e308, -0.0, 0.0, 0.0)
        .cylinder("c1", 0.0, -5.0)
}
