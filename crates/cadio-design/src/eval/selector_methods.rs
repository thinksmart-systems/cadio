//! Selector-based `Part` DSL method evaluators (`fillet_selected`, `chamfer_selected`,
//! `draft_selected`, `shell_selected`).

use super::*;

impl EvalCtx<'_> {
    pub(super) fn eval_fillet_selected(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
        let selector = expect_edge_selector(&args[2], arg_exprs[2].span(), self.source)?;
        let radius = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
        let cmd = Command::Fillet(FilletParams {
            id: target.clone(),
            radius: radius.value,
            selector: Some(selector.clone()),
            ..Default::default()
        });
        self.validate_cmd(&tp.part, &id, &cmd, span)?;
        tp.part = tp
            .part
            .fillet_selected(&id, &target, selector, radius.value);
        tp.feature_metas.push(FeatureMeta {
            line,
            fields: self.scalar_fields(&[("radius", radius)], active_loop),
        });
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_chamfer_selected(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
        let selector = expect_edge_selector(&args[2], arg_exprs[2].span(), self.source)?;
        let distance = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
        let cmd = Command::Chamfer(ChamferParams {
            id: target.clone(),
            distance: distance.value,
            selector: Some(selector.clone()),
            ..Default::default()
        });
        self.validate_cmd(&tp.part, &id, &cmd, span)?;
        tp.part = tp
            .part
            .chamfer_selected(&id, &target, selector, distance.value);
        tp.feature_metas.push(FeatureMeta {
            line,
            fields: self.scalar_fields(&[("distance", distance)], active_loop),
        });
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_draft_selected(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
        let selector = expect_face_selector(&args[2], arg_exprs[2].span(), self.source)?;
        let neutral_plane = expect_plane_ref(&args[3], arg_exprs[3].span(), self.source)?;
        let pull_direction = expect_direction_ref(&args[4], arg_exprs[4].span(), self.source)?;
        let angle_degrees = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
        let cmd = Command::Draft(DraftParams {
            id: target.clone(),
            faces: Vec::new(),
            face_ids: None,
            neutral_plane: neutral_plane.to_plane_ref(),
            pull_direction: pull_direction.to_direction_ref(),
            angle_degrees: angle_degrees.value,
            unit: None,
            selector: Some(selector.clone()),
        });
        self.validate_cmd(&tp.part, &id, &cmd, span)?;
        tp.part = tp.part.draft_selected(
            &id,
            &target,
            selector,
            neutral_plane.to_plane_ref(),
            pull_direction.to_direction_ref(),
            angle_degrees.value,
        );
        let mut fields = Vec::new();
        neutral_plane.push_fields("neutral_plane", active_loop, &mut fields);
        pull_direction.push_fields("pull_direction", active_loop, &mut fields);
        push_scalar_field("angle_degrees", &angle_degrees, active_loop, &mut fields);
        tp.feature_metas.push(FeatureMeta { line, fields });
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_shell_selected(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
        let wall = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
        let selector = expect_face_selector(&args[3], arg_exprs[3].span(), self.source)?;
        let cmd = Command::Shell(ShellParams {
            id: target.clone(),
            wall: wall.value,
            selector: Some(selector.clone()),
            ..Default::default()
        });
        self.validate_cmd(&tp.part, &id, &cmd, span)?;
        tp.part = tp.part.shell_selected(&id, &target, wall.value, selector);
        tp.feature_metas.push(FeatureMeta {
            line,
            fields: self.scalar_fields(&[("wall", wall)], active_loop),
        });
        Ok(Value::Part(tp))
    }
}
