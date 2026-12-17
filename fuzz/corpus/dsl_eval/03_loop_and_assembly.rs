pub fn bracket() -> Part {
    let mut part = Part::new("bracket")
        .box_("b1", 40.0, 30.0, 6.0, 1.0);
    for i in 0..3 {
        part = part.cut_hole_at(&format!("h_{i}"), "b1", (i as f64) * 10.0, 0.0, 2.0);
    }
    part
}

pub fn product() -> Result<Assembly, String> {
    let assembly = Assembly::new("product")
        .place("bracket", Placement::at(mm(0.0), mm(0.0), mm(0.0)), 1)?;
    Ok(assembly)
}
