//! `eval_rust_dsl` support for built-in [`crate::standard`] parametric parts and
//! legacy [`crate::stdlib`] helpers without any external plugin host or Wasm runtime.

use super::*;
use crate::standard::{
    BearingBuilder, BearingSeries, CoilSpringBuilder, ExternalThreadBuilder, ExtrusionSeries,
    FastenerStandard, GearBuilder, Handedness, HexBoltBuilder, HexNutBuilder, IsoMetricSize,
    ShcsBuilder, SpringEndStyle, StandardPartError, TSlotExtrusionBuilder, ThreadMode,
    ThreadPitchSeries, WasherBuilder,
};

#[derive(Clone, Debug)]
pub(super) enum StandardEnumValue {
    IsoMetricSize(IsoMetricSize),
    ThreadMode(ThreadMode),
    Handedness(Handedness),
    FastenerStandard(FastenerStandard),
    ThreadPitchSeries(ThreadPitchSeries),
    BearingSeries(BearingSeries),
    ExtrusionSeries(ExtrusionSeries),
    SpringEndStyle(SpringEndStyle),
}

impl StandardEnumValue {
    pub(super) fn kind_name(&self) -> &'static str {
        match self {
            Self::IsoMetricSize(_) => "IsoMetricSize",
            Self::ThreadMode(_) => "ThreadMode",
            Self::Handedness(_) => "Handedness",
            Self::FastenerStandard(_) => "FastenerStandard",
            Self::ThreadPitchSeries(_) => "ThreadPitchSeries",
            Self::BearingSeries(_) => "BearingSeries",
            Self::ExtrusionSeries(_) => "ExtrusionSeries",
            Self::SpringEndStyle(_) => "SpringEndStyle",
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct TrackedCoilSpringBuilder {
    builder: CoilSpringBuilder,
    wire_diameter: TrackedScalar,
    mean_diameter: TrackedScalar,
    active_coils: TrackedScalar,
    free_length: TrackedScalar,
    compressed_length: Option<TrackedScalar>,
    travel: Option<TrackedScalar>,
}

#[derive(Clone, Debug)]
pub(super) enum StandardBuilderValue {
    HexBolt(HexBoltBuilder),
    Shcs(ShcsBuilder),
    HexNut(HexNutBuilder),
    Washer(WasherBuilder),
    Thread(ExternalThreadBuilder),
    Gear(GearBuilder),
    Bearing(BearingBuilder),
    Extrusion(TSlotExtrusionBuilder),
    CoilSpring(Box<TrackedCoilSpringBuilder>),
}

impl StandardBuilderValue {
    pub(super) fn kind_name(&self) -> &'static str {
        match self {
            Self::HexBolt(_) => "HexBoltBuilder",
            Self::Shcs(_) => "ShcsBuilder",
            Self::HexNut(_) => "HexNutBuilder",
            Self::Washer(_) => "WasherBuilder",
            Self::Thread(_) => "ExternalThreadBuilder",
            Self::Gear(_) => "GearBuilder",
            Self::Bearing(_) => "BearingBuilder",
            Self::Extrusion(_) => "TSlotExtrusionBuilder",
            Self::CoilSpring(_) => "CoilSpringBuilder",
        }
    }
}

fn strip_standard_prefix(path: &str) -> &str {
    for prefix in [
        "cadio_design::standard::fasteners::",
        "cadio_design::standard::threads::",
        "cadio_design::standard::gears::",
        "cadio_design::standard::bearings::",
        "cadio_design::standard::extrusions::",
        "cadio_design::standard::springs::",
        "cadio_design::standard::",
        "standard::fasteners::",
        "standard::threads::",
        "standard::gears::",
        "standard::bearings::",
        "standard::extrusions::",
        "standard::springs::",
        "standard::",
        "cadio_kernel::thread::",
        "cadio_kernel::gear::",
        "cadio_kernel::spring::",
        "cadio_design::",
    ] {
        if let Some(rest) = path.strip_prefix(prefix) {
            return rest;
        }
    }
    path
}

fn tracked_part_from_standard(part: Part, line: usize) -> Value {
    let feature_metas = (0..part.features().len())
        .map(|_| FeatureMeta {
            line,
            fields: Vec::new(),
        })
        .collect();
    Value::Part(TrackedPart {
        part,
        feature_metas,
        explicit_binds: Vec::new(),
        tracked_anchors: BTreeMap::new(),
    })
}

fn expect_iso_size(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<IsoMetricSize, DslEvalError> {
    match val {
        Value::StandardEnum(StandardEnumValue::IsoMetricSize(size)) => Ok(*size),
        Value::Str(s) => IsoMetricSize::parse(s)
            .ok_or_else(|| source.err(span, format!("unknown ISO metric size `{s}`"))),
        other => Err(source.err(
            span,
            format!("expected `IsoMetricSize`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_thread_mode(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<ThreadMode, DslEvalError> {
    match val {
        Value::StandardEnum(StandardEnumValue::ThreadMode(m)) => Ok(*m),
        other => Err(source.err(
            span,
            format!("expected `ThreadMode`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_handedness(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Handedness, DslEvalError> {
    match val {
        Value::StandardEnum(StandardEnumValue::Handedness(h)) => Ok(*h),
        other => Err(source.err(
            span,
            format!("expected `Handedness`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_fastener_standard(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<FastenerStandard, DslEvalError> {
    match val {
        Value::StandardEnum(StandardEnumValue::FastenerStandard(s)) => Ok(*s),
        other => Err(source.err(
            span,
            format!(
                "expected `FastenerStandard`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_pitch_series(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<ThreadPitchSeries, DslEvalError> {
    match val {
        Value::StandardEnum(StandardEnumValue::ThreadPitchSeries(s)) => Ok(*s),
        other => Err(source.err(
            span,
            format!(
                "expected `ThreadPitchSeries`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_bearing_series(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<BearingSeries, DslEvalError> {
    match val {
        Value::StandardEnum(StandardEnumValue::BearingSeries(s)) => Ok(*s),
        Value::Str(s) => BearingSeries::parse(s)
            .ok_or_else(|| source.err(span, format!("unknown ISO 15 bearing series `{s}`"))),
        other => Err(source.err(
            span,
            format!("expected `BearingSeries`, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_extrusion_series(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<ExtrusionSeries, DslEvalError> {
    match val {
        Value::StandardEnum(StandardEnumValue::ExtrusionSeries(s)) => Ok(*s),
        Value::Str(s) => ExtrusionSeries::parse(s)
            .ok_or_else(|| source.err(span, format!("unknown T-slot extrusion series `{s}`"))),
        other => Err(source.err(
            span,
            format!(
                "expected `ExtrusionSeries`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_placement_val(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Placement, DslEvalError> {
    match val {
        Value::Placement(tp) => Ok(tp.placement),
        other => Err(source.err(
            span,
            format!("expected `Placement`, found {}", value_kind_name(other)),
        )),
    }
}

impl EvalCtx<'_> {
    /// Resolve `standard::*` enum variants such as `IsoMetricSize::M8`, `ThreadMode::TrueHelical`,
    /// `BearingSeries::B608`, `ExtrusionSeries::S2020`, `Handedness::Right`, etc.
    pub(super) fn try_eval_standard_path(&self, joined: &str) -> Option<Value> {
        let short = strip_standard_prefix(joined);
        if let Some(variant) = short.strip_prefix("IsoMetricSize::")
            && let Some(size) = IsoMetricSize::parse(variant)
        {
            return Some(Value::StandardEnum(StandardEnumValue::IsoMetricSize(size)));
        }
        if let Some(variant) = short.strip_prefix("BearingSeries::")
            && let Some(series) = BearingSeries::parse(variant)
        {
            return Some(Value::StandardEnum(StandardEnumValue::BearingSeries(
                series,
            )));
        }
        if let Some(variant) = short.strip_prefix("ExtrusionSeries::")
            && let Some(series) = ExtrusionSeries::parse(variant)
        {
            return Some(Value::StandardEnum(StandardEnumValue::ExtrusionSeries(
                series,
            )));
        }
        let val = match short {
            "ThreadMode::Cosmetic" => StandardEnumValue::ThreadMode(ThreadMode::Cosmetic),
            "ThreadMode::TrueHelical" => StandardEnumValue::ThreadMode(ThreadMode::TrueHelical),
            "Handedness::Right" => StandardEnumValue::Handedness(Handedness::Right),
            "Handedness::Left" => StandardEnumValue::Handedness(Handedness::Left),
            "FastenerStandard::Iso4014" => {
                StandardEnumValue::FastenerStandard(FastenerStandard::Iso4014)
            }
            "FastenerStandard::Iso4017" => {
                StandardEnumValue::FastenerStandard(FastenerStandard::Iso4017)
            }
            "ThreadPitchSeries::Coarse" => {
                StandardEnumValue::ThreadPitchSeries(ThreadPitchSeries::Coarse)
            }
            "ThreadPitchSeries::Fine" => {
                StandardEnumValue::ThreadPitchSeries(ThreadPitchSeries::Fine)
            }
            "SpringEndStyle::Open" => StandardEnumValue::SpringEndStyle(SpringEndStyle::Open),
            "SpringEndStyle::ClosedAndGround" => {
                StandardEnumValue::SpringEndStyle(SpringEndStyle::ClosedAndGround)
            }
            _ => return None,
        };
        Some(Value::StandardEnum(val))
    }

    /// Evaluate `standard::*` and `stdlib::*` constructors in `eval_rust_dsl`.
    pub(super) fn try_eval_standard_call(
        &self,
        fn_name: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Option<Value>, DslEvalError> {
        let line = self.source.line_col(span).0;
        let map_std_err = |err: StandardPartError| self.source.err(span, err.to_string());

        // Legacy `stdlib::*` direct calls remain supported cleanly in `eval_rust_dsl`.
        if let Some(stdlib_fn) = fn_name
            .strip_prefix("cadio_design::stdlib::")
            .or_else(|| fn_name.strip_prefix("stdlib::"))
        {
            return self
                .eval_stdlib_call(stdlib_fn, args, arg_exprs, line, span)
                .map(Some);
        }

        let short = strip_standard_prefix(fn_name);
        let result = match short {
            "ThreadPitchSeries::Custom" => {
                check_arity(fn_name, args, 1, span, self.source)?;
                let pitch = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                Value::StandardEnum(StandardEnumValue::ThreadPitchSeries(
                    ThreadPitchSeries::Custom(pitch.value),
                ))
            }
            "hex_bolt" | "HexBoltBuilder::iso" | "HexBoltBuilder::iso_4017" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let size = expect_iso_size(&args[1], arg_exprs[1].span(), self.source)?;
                let len = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::HexBolt(
                    HexBoltBuilder::iso_4017(name, size, len.value),
                )))
            }
            "HexBoltBuilder::iso_4014" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let size = expect_iso_size(&args[1], arg_exprs[1].span(), self.source)?;
                let len = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::HexBolt(
                    HexBoltBuilder::iso_4014(name, size, len.value),
                )))
            }
            "hex_bolt_custom" | "HexBoltBuilder::custom" => {
                check_arity(fn_name, args, 6, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let d = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let pitch = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let len = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let af = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                let hh = expect_into_mm(&args[5], arg_exprs[5].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::HexBolt(
                    HexBoltBuilder::custom(
                        name,
                        d.value,
                        pitch.value,
                        len.value,
                        af.value,
                        hh.value,
                    ),
                )))
            }
            "socket_head_cap_screw" | "ShcsBuilder::iso" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let size = expect_iso_size(&args[1], arg_exprs[1].span(), self.source)?;
                let len = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::Shcs(ShcsBuilder::iso(
                    name, size, len.value,
                ))))
            }
            "hex_nut" | "HexNutBuilder::iso" => {
                check_arity(fn_name, args, 2, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let size = expect_iso_size(&args[1], arg_exprs[1].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::HexNut(HexNutBuilder::iso(
                    name, size,
                ))))
            }
            "hex_nut_custom" | "HexNutBuilder::custom" => {
                check_arity(fn_name, args, 5, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let d = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let pitch = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let af = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let h = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::HexNut(
                    HexNutBuilder::custom(name, d.value, pitch.value, af.value, h.value),
                )))
            }
            "washer" | "WasherBuilder::iso" => {
                check_arity(fn_name, args, 2, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let size = expect_iso_size(&args[1], arg_exprs[1].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::Washer(WasherBuilder::iso(
                    name, size,
                ))))
            }
            "washer_custom" | "WasherBuilder::custom" => {
                check_arity(fn_name, args, 4, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let id = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let od = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let t = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::Washer(
                    WasherBuilder::custom(name, id.value, od.value, t.value),
                )))
            }
            "iso_metric_thread" | "ExternalThreadBuilder::iso" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let size = expect_iso_size(&args[1], arg_exprs[1].span(), self.source)?;
                let len = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::Thread(
                    ExternalThreadBuilder::iso(name, size, len.value),
                )))
            }
            "external_thread" | "ExternalThreadBuilder::custom" => {
                check_arity(fn_name, args, 4, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let d = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let pitch = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let len = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::Thread(
                    ExternalThreadBuilder::custom(name, d.value, pitch.value, len.value),
                )))
            }
            "spur_gear" | "GearBuilder::spur" => {
                check_arity(fn_name, args, 4, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let module = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let teeth = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                let face_w = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::Gear(GearBuilder::spur(
                    name,
                    module.value,
                    teeth,
                    face_w.value,
                ))))
            }
            "helical_gear" | "GearBuilder::helical" => {
                check_arity(fn_name, args, 5, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let module = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let teeth = expect_usize(&args[2], arg_exprs[2].span(), self.source)?;
                let face_w = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let beta = expect_into_deg(&args[4], arg_exprs[4].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::Gear(GearBuilder::helical(
                    name,
                    module.value,
                    teeth,
                    face_w.value,
                    beta.value,
                ))))
            }
            "bearing" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let series = expect_bearing_series(&args[1], arg_exprs[1].span(), self.source)?;
                let place = expect_placement_val(&args[2], arg_exprs[2].span(), self.source)?;
                let part = crate::standard::bearing(&name, series, place).map_err(map_std_err)?;
                tracked_part_from_standard(part, line)
            }
            "custom_bearing" => {
                check_arity(fn_name, args, 5, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let bore = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let outer = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let width = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let place = expect_placement_val(&args[4], arg_exprs[4].span(), self.source)?;
                let part = crate::standard::custom_bearing(
                    &name,
                    bore.value,
                    outer.value,
                    width.value,
                    place,
                )
                .map_err(map_std_err)?;
                tracked_part_from_standard(part, line)
            }
            "BearingBuilder::iso" => {
                check_arity(fn_name, args, 2, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let series = expect_bearing_series(&args[1], arg_exprs[1].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::Bearing(
                    BearingBuilder::iso(name, series),
                )))
            }
            "BearingBuilder::custom" => {
                check_arity(fn_name, args, 4, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let bore = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let outer = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let width = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::Bearing(
                    BearingBuilder::custom(name, bore.value, outer.value, width.value),
                )))
            }
            "t_slot_extrusion" => {
                check_arity(fn_name, args, 4, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let series = expect_extrusion_series(&args[1], arg_exprs[1].span(), self.source)?;
                let len = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let place = expect_placement_val(&args[3], arg_exprs[3].span(), self.source)?;
                let part = crate::standard::t_slot_extrusion(&name, series, len.value, place)
                    .map_err(map_std_err)?;
                tracked_part_from_standard(part, line)
            }
            "custom_t_slot_extrusion" => {
                check_arity(fn_name, args, 4, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let size = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let len = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let place = expect_placement_val(&args[3], arg_exprs[3].span(), self.source)?;
                let part =
                    crate::standard::custom_t_slot_extrusion(&name, size.value, len.value, place)
                        .map_err(map_std_err)?;
                tracked_part_from_standard(part, line)
            }
            "TSlotExtrusionBuilder::series" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let series = expect_extrusion_series(&args[1], arg_exprs[1].span(), self.source)?;
                let len = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::Extrusion(
                    TSlotExtrusionBuilder::series(name, series, len.value),
                )))
            }
            "TSlotExtrusionBuilder::custom" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let size = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let len = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::Extrusion(
                    TSlotExtrusionBuilder::custom(name, size.value, len.value),
                )))
            }
            "compression_spring" | "CoilSpringBuilder::new" => {
                check_arity(fn_name, args, 5, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let wire_d = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let mean_d = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let coils = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let free_l = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                Value::StandardBuilder(Box::new(StandardBuilderValue::CoilSpring(Box::new(
                    TrackedCoilSpringBuilder {
                        builder: CoilSpringBuilder::new(
                            name,
                            wire_d.value,
                            mean_d.value,
                            coils.value,
                            free_l.value,
                        ),
                        wire_diameter: wire_d,
                        mean_diameter: mean_d,
                        active_coils: coils,
                        free_length: free_l,
                        compressed_length: None,
                        travel: None,
                    },
                ))))
            }
            _ => return Ok(None),
        };
        Ok(Some(result))
    }

    /// Evaluate fluent methods on [`StandardBuilderValue`] receivers in `eval_rust_dsl`.
    pub(super) fn eval_standard_builder_method(
        &self,
        builder: StandardBuilderValue,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let map_err = |err: StandardPartError| self.source.err(span, err.to_string());
        match builder {
            StandardBuilderValue::HexBolt(b) => match method {
                "standard" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let std = expect_fastener_standard(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::HexBolt(b.standard(std)),
                    )))
                }
                "pitch_mm" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let p = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::HexBolt(b.pitch_mm(p.value)),
                    )))
                }
                "pitch_series" => {
                    check_arity(method, args, 2, span, self.source)?;
                    let sz = expect_iso_size(&args[0], arg_exprs[0].span(), self.source)?;
                    let ser = expect_pitch_series(&args[1], arg_exprs[1].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::HexBolt(b.pitch_series(sz, ser)),
                    )))
                }
                "thread_mode" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let m = expect_thread_mode(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::HexBolt(b.thread_mode(m)),
                    )))
                }
                "handedness" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let h = expect_handedness(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::HexBolt(b.handedness(h)),
                    )))
                }
                "lead_in_turns" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let t = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::HexBolt(b.lead_in_turns(t.value)),
                    )))
                }
                "lead_out_turns" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let t = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::HexBolt(b.lead_out_turns(t.value)),
                    )))
                }
                "placed" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let pl = expect_placement_val(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::HexBolt(b.placed(pl)),
                    )))
                }
                "build" => {
                    check_arity(method, args, 0, span, self.source)?;
                    let part = b.build().map_err(map_err)?;
                    Ok(tracked_part_from_standard(part, line))
                }
                _ => Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on HexBoltBuilder"),
                )),
            },
            StandardBuilderValue::Shcs(b) => match method {
                "pitch_mm" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let p = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Shcs(b.pitch_mm(p.value)),
                    )))
                }
                "thread_mode" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let m = expect_thread_mode(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Shcs(b.thread_mode(m)),
                    )))
                }
                "handedness" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let h = expect_handedness(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Shcs(b.handedness(h)),
                    )))
                }
                "lead_in_turns" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let t = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Shcs(b.lead_in_turns(t.value)),
                    )))
                }
                "lead_out_turns" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let t = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Shcs(b.lead_out_turns(t.value)),
                    )))
                }
                "placed" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let pl = expect_placement_val(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Shcs(b.placed(pl)),
                    )))
                }
                "build" => {
                    check_arity(method, args, 0, span, self.source)?;
                    let part = b.build().map_err(map_err)?;
                    Ok(tracked_part_from_standard(part, line))
                }
                _ => Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on ShcsBuilder"),
                )),
            },
            StandardBuilderValue::HexNut(b) => match method {
                "pitch_mm" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let p = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::HexNut(b.pitch_mm(p.value)),
                    )))
                }
                "across_flats_mm" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let af = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::HexNut(b.across_flats_mm(af.value)),
                    )))
                }
                "height_mm" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let h = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::HexNut(b.height_mm(h.value)),
                    )))
                }
                "placed" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let pl = expect_placement_val(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::HexNut(b.placed(pl)),
                    )))
                }
                "build" => {
                    check_arity(method, args, 0, span, self.source)?;
                    let part = b.build().map_err(map_err)?;
                    Ok(tracked_part_from_standard(part, line))
                }
                _ => Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on HexNutBuilder"),
                )),
            },
            StandardBuilderValue::Washer(b) => match method {
                "placed" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let pl = expect_placement_val(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Washer(b.placed(pl)),
                    )))
                }
                "build" => {
                    check_arity(method, args, 0, span, self.source)?;
                    let part = b.build().map_err(map_err)?;
                    Ok(tracked_part_from_standard(part, line))
                }
                _ => Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on WasherBuilder"),
                )),
            },
            StandardBuilderValue::Thread(b) => match method {
                "pitch_mm" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let p = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Thread(b.pitch_mm(p.value)),
                    )))
                }
                "mode" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let m = expect_thread_mode(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Thread(b.mode(m)),
                    )))
                }
                "handedness" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let h = expect_handedness(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Thread(b.handedness(h)),
                    )))
                }
                "lead_in_turns" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let t = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Thread(b.lead_in_turns(t.value)),
                    )))
                }
                "lead_out_turns" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let t = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Thread(b.lead_out_turns(t.value)),
                    )))
                }
                "placed" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let pl = expect_placement_val(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Thread(b.placed(pl)),
                    )))
                }
                "build" => {
                    check_arity(method, args, 0, span, self.source)?;
                    let part = b.build().map_err(map_err)?;
                    Ok(tracked_part_from_standard(part, line))
                }
                _ => Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on ExternalThreadBuilder"),
                )),
            },
            StandardBuilderValue::Gear(b) => match method {
                "pressure_angle_deg" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let a = expect_into_deg(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Gear(b.pressure_angle_deg(a.value)),
                    )))
                }
                "helix_angle_deg" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let a = expect_into_deg(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Gear(b.helix_angle_deg(a.value)),
                    )))
                }
                "profile_shift" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let x = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Gear(b.profile_shift(x.value)),
                    )))
                }
                "backlash_mm" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let j = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Gear(b.backlash_mm(j.value)),
                    )))
                }
                "root_fillet_mm" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let r = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Gear(b.root_fillet_mm(r.value)),
                    )))
                }
                "bore_diameter_mm" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let d = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Gear(b.bore_diameter_mm(d.value)),
                    )))
                }
                "keyway" => {
                    check_arity(method, args, 2, span, self.source)?;
                    let w = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                    let d = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Gear(b.keyway(w.value, d.value)),
                    )))
                }
                "din_6885_keyway" => {
                    check_arity(method, args, 0, span, self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Gear(b.din_6885_keyway()),
                    )))
                }
                "placed" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let pl = expect_placement_val(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Gear(b.placed(pl)),
                    )))
                }
                "build" => {
                    check_arity(method, args, 0, span, self.source)?;
                    let part = b.build().map_err(map_err)?;
                    Ok(tracked_part_from_standard(part, line))
                }
                _ => Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on GearBuilder"),
                )),
            },
            StandardBuilderValue::Bearing(b) => match method {
                "placed" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let pl = expect_placement_val(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Bearing(b.placed(pl)),
                    )))
                }
                "build" => {
                    check_arity(method, args, 0, span, self.source)?;
                    let part = b.build().map_err(map_err)?;
                    Ok(tracked_part_from_standard(part, line))
                }
                _ => Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on BearingBuilder"),
                )),
            },
            StandardBuilderValue::Extrusion(b) => match method {
                "placed" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let pl = expect_placement_val(&args[0], arg_exprs[0].span(), self.source)?;
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::Extrusion(b.placed(pl)),
                    )))
                }
                "build" => {
                    check_arity(method, args, 0, span, self.source)?;
                    let part = b.build().map_err(map_err)?;
                    Ok(tracked_part_from_standard(part, line))
                }
                _ => Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on TSlotExtrusionBuilder"),
                )),
            },
            StandardBuilderValue::CoilSpring(mut b) => match method {
                "compressed_length" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let cl = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                    b.builder = b.builder.compressed_length(cl.value);
                    b.compressed_length = Some(cl);
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::CoilSpring(b),
                    )))
                }
                "travel" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let t = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                    b.builder = b.builder.travel(t.value);
                    b.travel = Some(t);
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::CoilSpring(b),
                    )))
                }
                "right_handed" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let rh = expect_bool(&args[0], arg_exprs[0].span(), self.source)?;
                    b.builder = b.builder.right_handed(rh);
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::CoilSpring(b),
                    )))
                }
                "left_handed" => {
                    check_arity(method, args, 0, span, self.source)?;
                    b.builder = b.builder.left_handed();
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::CoilSpring(b),
                    )))
                }
                "end_style" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let style = match &args[0] {
                        Value::StandardEnum(StandardEnumValue::SpringEndStyle(s)) => *s,
                        Value::Str(s) => SpringEndStyle::parse(s).ok_or_else(|| {
                            self.source
                                .err(arg_exprs[0].span(), format!("unknown SpringEndStyle `{s}`"))
                        })?,
                        other => {
                            return Err(self.source.err(
                                arg_exprs[0].span(),
                                format!(
                                    "expected `SpringEndStyle`, found {}",
                                    value_kind_name(other)
                                ),
                            ));
                        }
                    };
                    b.builder = b.builder.end_style(style);
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::CoilSpring(b),
                    )))
                }
                "open_ends" => {
                    check_arity(method, args, 0, span, self.source)?;
                    b.builder = b.builder.open_ends();
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::CoilSpring(b),
                    )))
                }
                "closed_and_ground" => {
                    check_arity(method, args, 0, span, self.source)?;
                    b.builder = b.builder.closed_and_ground();
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::CoilSpring(b),
                    )))
                }
                "placed" => {
                    check_arity(method, args, 1, span, self.source)?;
                    let pl = expect_placement_val(&args[0], arg_exprs[0].span(), self.source)?;
                    b.builder = b.builder.placed(pl);
                    Ok(Value::StandardBuilder(Box::new(
                        StandardBuilderValue::CoilSpring(b),
                    )))
                }
                "build" => {
                    check_arity(method, args, 0, span, self.source)?;
                    let active_loop = self.active_loop();
                    let part = b.builder.build().map_err(map_err)?;
                    let mut fields = self.scalar_fields(
                        &[
                            ("wire_diameter", b.wire_diameter),
                            ("mean_diameter", b.mean_diameter),
                            ("active_coils", b.active_coils),
                            ("free_length", b.free_length),
                        ],
                        active_loop,
                    );
                    if let Some(cl) = b.compressed_length {
                        push_scalar_field("compressed_length", &cl, active_loop, &mut fields);
                    }
                    if let Some(t) = b.travel {
                        push_scalar_field("travel", &t, active_loop, &mut fields);
                    }
                    let mut feature_metas = Vec::with_capacity(part.features().len());
                    for (idx, _) in part.features().iter().enumerate() {
                        feature_metas.push(FeatureMeta {
                            line,
                            fields: if idx == 0 {
                                std::mem::take(&mut fields)
                            } else {
                                Vec::new()
                            },
                        });
                    }
                    Ok(Value::Part(TrackedPart {
                        part,
                        feature_metas,
                        explicit_binds: Vec::new(),
                        tracked_anchors: BTreeMap::new(),
                    }))
                }
                _ => Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on CoilSpringBuilder"),
                )),
            },
        }
    }

    fn eval_stdlib_call(
        &self,
        fn_short: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let map_err = |err: crate::stdlib::StdlibError| self.source.err(span, err.to_string());
        let part = match fn_short {
            "hex_bolt" => {
                check_arity(fn_short, args, 5, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let d = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let l = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let hh = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let pl = expect_placement_val(&args[4], arg_exprs[4].span(), self.source)?;
                crate::stdlib::hex_bolt(&name, d.value, l.value, hh.value, pl).map_err(map_err)?
            }
            "socket_head_cap_screw" => {
                check_arity(fn_short, args, 7, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let hd = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let hh = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let sd = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let l = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                let sw = expect_into_mm(&args[5], arg_exprs[5].span(), self.source)?;
                let pl = expect_placement_val(&args[6], arg_exprs[6].span(), self.source)?;
                crate::stdlib::socket_head_cap_screw(
                    &name, hd.value, hh.value, sd.value, l.value, sw.value, pl,
                )
                .map_err(map_err)?
            }
            "washer" => {
                check_arity(fn_short, args, 5, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let id = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let od = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let t = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let pl = expect_placement_val(&args[4], arg_exprs[4].span(), self.source)?;
                crate::stdlib::washer(&name, id.value, od.value, t.value, pl).map_err(map_err)?
            }
            "ball_bearing" => {
                check_arity(fn_short, args, 5, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let bore = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let outer = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let w = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let pl = expect_placement_val(&args[4], arg_exprs[4].span(), self.source)?;
                crate::stdlib::ball_bearing(&name, bore.value, outer.value, w.value, pl)
                    .map_err(map_err)?
            }
            "t_slot_extrusion" => {
                check_arity(fn_short, args, 4, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let s = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let l = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let pl = expect_placement_val(&args[3], arg_exprs[3].span(), self.source)?;
                crate::stdlib::t_slot_extrusion(&name, s.value, l.value, pl).map_err(map_err)?
            }
            "snap_cantilever" => {
                check_arity(fn_short, args, 7, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let l = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let w = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let t = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let hd = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                let hh = expect_into_mm(&args[5], arg_exprs[5].span(), self.source)?;
                let pl = expect_placement_val(&args[6], arg_exprs[6].span(), self.source)?;
                crate::stdlib::snap_cantilever(
                    &name, l.value, w.value, t.value, hd.value, hh.value, pl,
                )
                .map_err(map_err)?
            }
            _ => {
                return Err(self
                    .source
                    .err(span, format!("unsupported stdlib function `{fn_short}`")));
            }
        };
        Ok(tracked_part_from_standard(part, line))
    }
}
