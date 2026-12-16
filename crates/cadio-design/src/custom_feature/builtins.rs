//! Built-in reference custom features exercising the `CustomFeature` SDK end to end.

use std::collections::BTreeMap;

use cadio_model::{
    CustomFeatureParam, CustomFeatureParamError, CustomFeatureParamKind, CustomFeatureSchema,
};
use serde_json::{Value, json};

use crate::custom_feature::{
    CustomFeature, CustomFeatureError, CustomFeatureRegistry, param_f64, param_str,
};
use crate::part::Part;
use crate::placement::Placement;
use crate::sketch::{Plane, Sketch};
use crate::unit::mm;

/// Register all built-in reference custom features into `registry`.
pub fn register_builtins(registry: &mut CustomFeatureRegistry) {
    registry
        .register(CounterboreHole)
        .register(MountingBoss)
        .register(SnapCantileverFeature);
}

/// Through hole with concentric cylindrical counterbore pocket cut into a target solid.
pub struct CounterboreHole;

impl CustomFeature for CounterboreHole {
    fn schema(&self) -> CustomFeatureSchema {
        CustomFeatureSchema {
            type_id: "cadio.std/counterbore_hole".to_owned(),
            version: "1.0.0".to_owned(),
            display_name: "Counterbore Hole".to_owned(),
            category: "holes".to_owned(),
            summary: "Through clearance hole with a concentric cylindrical counterbore.".to_owned(),
            params: vec![
                CustomFeatureParam {
                    name: "target".to_owned(),
                    label: "Target Body".to_owned(),
                    kind: CustomFeatureParamKind::BodyRef,
                    default: json!(""),
                    min: None,
                    max: None,
                    description: Some("Feature id of the solid to cut into".to_owned()),
                },
                CustomFeatureParam {
                    name: "x".to_owned(),
                    label: "Center X".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(0.0),
                    min: Some(-10_000.0),
                    max: Some(10_000.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "y".to_owned(),
                    label: "Center Y".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(0.0),
                    min: Some(-10_000.0),
                    max: Some(10_000.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "through_diameter".to_owned(),
                    label: "Through Diameter".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(6.6),
                    min: Some(0.5),
                    max: Some(500.0),
                    description: Some("Clearance shaft hole diameter".to_owned()),
                },
                CustomFeatureParam {
                    name: "bore_diameter".to_owned(),
                    label: "Counterbore Diameter".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(11.0),
                    min: Some(1.0),
                    max: Some(600.0),
                    description: Some("Socket head recess diameter".to_owned()),
                },
                CustomFeatureParam {
                    name: "bore_depth".to_owned(),
                    label: "Counterbore Depth".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(6.0),
                    min: Some(0.2),
                    max: Some(500.0),
                    description: Some(
                        "Depth measured downward from top face z = plate_thickness".to_owned(),
                    ),
                },
                CustomFeatureParam {
                    name: "plate_thickness".to_owned(),
                    label: "Plate Thickness".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(12.0),
                    min: Some(0.5),
                    max: Some(1000.0),
                    description: Some("Nominal thickness of the target plate".to_owned()),
                },
            ],
        }
    }

    fn apply(
        &self,
        instance_id: &str,
        params: &BTreeMap<String, Value>,
        part: Part,
    ) -> Result<Part, CustomFeatureError> {
        let target = param_str(params, "target")?.trim();
        if target.is_empty() {
            return Err(CustomFeatureError::InvalidParam(
                CustomFeatureParamError::new("target", "target body id is required"),
            ));
        }
        let x = param_f64(params, "x")?;
        let y = param_f64(params, "y")?;
        let through_d = param_f64(params, "through_diameter")?;
        let bore_d = param_f64(params, "bore_diameter")?;
        let bore_depth = param_f64(params, "bore_depth")?;
        let thickness = param_f64(params, "plate_thickness")?;

        if bore_d <= through_d {
            return Err(CustomFeatureError::InvalidParam(
                CustomFeatureParamError::new(
                    "bore_diameter",
                    "counterbore diameter must exceed through_diameter",
                ),
            ));
        }
        if bore_depth >= thickness {
            return Err(CustomFeatureError::InvalidParam(
                CustomFeatureParamError::new(
                    "bore_depth",
                    "counterbore depth must be smaller than plate_thickness",
                ),
            ));
        }

        let through_tool = format!("{instance_id}__through_tool");
        let through_placed = format!("{instance_id}__through_place");
        let after_through = format!("{instance_id}__after_through");
        let bore_tool = format!("{instance_id}__bore_tool");
        let bore_placed = format!("{instance_id}__bore_place");
        let result_id = format!("{instance_id}__cut");

        // `body_command(w, h, thickness/2, thickness/2)` spans z in [-t/2, +t/2],
        // and `cylinder(r, h)` is also centered at z = 0.
        let overhang = 2.0;
        let through_h = thickness + 2.0 * overhang;
        let bore_h = bore_depth + overhang;
        let bore_center_z = 0.5 * thickness - bore_depth + 0.5 * bore_h;

        let next = part
            .cylinder(&through_tool, through_d * 0.5, through_h)
            .place_feature(
                &through_placed,
                &through_tool,
                Placement::at(mm(x), mm(y), mm(0.0)),
            )
            .cut(&after_through, target, &through_tool)
            .cylinder(&bore_tool, bore_d * 0.5, bore_h)
            .place_feature(
                &bore_placed,
                &bore_tool,
                Placement::at(mm(x), mm(y), mm(bore_center_z)),
            )
            .cut(&result_id, &after_through, &bore_tool);
        Ok(next)
    }
}

/// Hollow cylindrical mounting boss, standalone or unioned onto an existing body.
pub struct MountingBoss;

impl CustomFeature for MountingBoss {
    fn schema(&self) -> CustomFeatureSchema {
        CustomFeatureSchema {
            type_id: "cadio.std/mounting_boss".to_owned(),
            version: "1.0.0".to_owned(),
            display_name: "Mounting Boss".to_owned(),
            category: "enclosure".to_owned(),
            summary: "Hollow cylindrical standoff boss, optionally merged into a base body."
                .to_owned(),
            params: vec![
                CustomFeatureParam {
                    name: "target".to_owned(),
                    label: "Base Body (optional)".to_owned(),
                    kind: CustomFeatureParamKind::BodyRef,
                    default: json!(""),
                    min: None,
                    max: None,
                    description: Some(
                        "Leave empty for a standalone boss, or name a body to union onto"
                            .to_owned(),
                    ),
                },
                CustomFeatureParam {
                    name: "x".to_owned(),
                    label: "Center X".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(0.0),
                    min: Some(-10_000.0),
                    max: Some(10_000.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "y".to_owned(),
                    label: "Center Y".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(0.0),
                    min: Some(-10_000.0),
                    max: Some(10_000.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "z".to_owned(),
                    label: "Base Z".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(0.0),
                    min: Some(-10_000.0),
                    max: Some(10_000.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "outer_diameter".to_owned(),
                    label: "Outer Diameter".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(12.0),
                    min: Some(1.0),
                    max: Some(500.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "inner_diameter".to_owned(),
                    label: "Inner Bore Diameter".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(5.0),
                    min: Some(0.5),
                    max: Some(490.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "height".to_owned(),
                    label: "Boss Height".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(15.0),
                    min: Some(0.5),
                    max: Some(1000.0),
                    description: None,
                },
            ],
        }
    }

    fn apply(
        &self,
        instance_id: &str,
        params: &BTreeMap<String, Value>,
        part: Part,
    ) -> Result<Part, CustomFeatureError> {
        let target = param_str(params, "target")?.trim();
        let x = param_f64(params, "x")?;
        let y = param_f64(params, "y")?;
        let z = param_f64(params, "z")?;
        let outer_d = param_f64(params, "outer_diameter")?;
        let inner_d = param_f64(params, "inner_diameter")?;
        let height = param_f64(params, "height")?;

        if outer_d <= inner_d {
            return Err(CustomFeatureError::InvalidParam(
                CustomFeatureParamError::new(
                    "outer_diameter",
                    "outer_diameter must exceed inner_diameter",
                ),
            ));
        }

        let outer_id = format!("{instance_id}__outer");
        let outer_place = format!("{instance_id}__outer_place");
        let bore_id = format!("{instance_id}__bore");
        let bore_place = format!("{instance_id}__bore_place");
        let boss_id = format!("{instance_id}__boss");

        let overhang = 1.0;
        let center_z = z + 0.5 * height;
        let mut next = part
            .cylinder(&outer_id, outer_d * 0.5, height)
            .place_feature(
                &outer_place,
                &outer_id,
                Placement::at(mm(x), mm(y), mm(center_z)),
            )
            .cylinder(&bore_id, inner_d * 0.5, height + 2.0 * overhang)
            .place_feature(
                &bore_place,
                &bore_id,
                Placement::at(mm(x), mm(y), mm(center_z)),
            )
            .cut(&boss_id, &outer_id, &bore_id);

        if !target.is_empty() {
            let merged_id = format!("{instance_id}__union");
            next = next.union(&merged_id, target, &boss_id);
        }
        Ok(next)
    }
}

/// Parametric cantilever snap-fit clip feature.
pub struct SnapCantileverFeature;

impl CustomFeature for SnapCantileverFeature {
    fn schema(&self) -> CustomFeatureSchema {
        CustomFeatureSchema {
            type_id: "cadio.std/snap_cantilever".to_owned(),
            version: "1.0.0".to_owned(),
            display_name: "Snap Cantilever".to_owned(),
            category: "enclosure".to_owned(),
            summary: "Cantilever snap-fit beam with tapered retention hook.".to_owned(),
            params: vec![
                CustomFeatureParam {
                    name: "length".to_owned(),
                    label: "Beam Length".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(18.0),
                    min: Some(2.0),
                    max: Some(500.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "width".to_owned(),
                    label: "Beam Width".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(6.0),
                    min: Some(1.0),
                    max: Some(200.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "thickness".to_owned(),
                    label: "Beam Thickness".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(2.0),
                    min: Some(0.5),
                    max: Some(100.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "hook_depth".to_owned(),
                    label: "Hook Undercut Depth".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(1.5),
                    min: Some(0.2),
                    max: Some(100.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "hook_length".to_owned(),
                    label: "Hook Length".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(4.0),
                    min: Some(0.5),
                    max: Some(200.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "x".to_owned(),
                    label: "Offset X".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(0.0),
                    min: Some(-10_000.0),
                    max: Some(10_000.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "y".to_owned(),
                    label: "Offset Y".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(0.0),
                    min: Some(-10_000.0),
                    max: Some(10_000.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "z".to_owned(),
                    label: "Offset Z".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(0.0),
                    min: Some(-10_000.0),
                    max: Some(10_000.0),
                    description: None,
                },
            ],
        }
    }

    fn apply(
        &self,
        instance_id: &str,
        params: &BTreeMap<String, Value>,
        part: Part,
    ) -> Result<Part, CustomFeatureError> {
        let length = param_f64(params, "length")?;
        let width = param_f64(params, "width")?;
        let thickness = param_f64(params, "thickness")?;
        let hook_depth = param_f64(params, "hook_depth")?;
        let hook_length = param_f64(params, "hook_length")?;
        let x = param_f64(params, "x")?;
        let y = param_f64(params, "y")?;
        let z = param_f64(params, "z")?;

        if hook_length >= length {
            return Err(CustomFeatureError::InvalidParam(
                CustomFeatureParamError::new(
                    "hook_length",
                    "hook_length must be smaller than length",
                ),
            ));
        }

        let profile_pts = vec![
            [0.0, 0.0],
            [length, 0.0],
            [length, thickness],
            [length - hook_length, thickness + hook_depth],
            [length - hook_length, thickness],
            [0.0, thickness],
        ];
        let body_id = format!("{instance_id}__beam");
        let sketch = Sketch::on(Plane::XY)
            .closed_loop(profile_pts)
            .extrude(0.5 * width, 0.5 * width);
        let mut next = part.sketch(&body_id, sketch);
        if x != 0.0 || y != 0.0 || z != 0.0 {
            let place_id = format!("{instance_id}__place");
            next = next.place_feature(&place_id, &body_id, Placement::at(mm(x), mm(y), mm(z)));
        }
        Ok(next)
    }
}
