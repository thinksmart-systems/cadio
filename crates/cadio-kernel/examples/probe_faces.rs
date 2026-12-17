fn main() {
    let Some(body) = cadio_kernel::fillet_four_body::body(20.0, 10.0, 10.0, 2.0) else {
        eprintln!("failed to build fillet_four_body");
        std::process::exit(1);
    };
    for (index, face) in body.shells[0].faces.iter().enumerate() {
        let surface = match body.surface(face.surface) {
            Some(cadio_model::SurfaceDef::Plane { .. }) => "plane".to_string(),
            Some(cadio_model::SurfaceDef::Cylinder { .. }) => "cylinder".to_string(),
            Some(cadio_model::SurfaceDef::Cone { .. }) => "cone".to_string(),
            Some(other) => format!("{other:?}").chars().take(12).collect(),
            None => "none".to_string(),
        };
        let mut kinds = Vec::new();
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                let kind = match body
                    .edge(coedge.edge)
                    .and_then(|edge| body.curve(edge.curve))
                {
                    Some(cadio_model::CurveDef::Line { .. }) => "line",
                    Some(cadio_model::CurveDef::Circle { .. }) => "circle",
                    Some(cadio_model::CurveDef::Ellipse { .. }) => "ellipse",
                    Some(cadio_model::CurveDef::CylinderSeam { .. }) => "seam",
                    _ => "other",
                };
                kinds.push(kind);
            }
        }
        println!(
            "face {index:2} {surface:9} loops {} edges {:?}",
            face.loops.len(),
            kinds
        );
    }
}
