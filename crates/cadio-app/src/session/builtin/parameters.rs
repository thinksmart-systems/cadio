use super::*;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetParameterParams {
    /// Parameter identifier (`[A-Za-z_][A-Za-z0-9_]*`).
    pub name: String,
    /// Scalar math expression (e.g. `"40"`, `"width * 2"`, `"sqrt(a*a + b*b)"`).
    pub expr: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveParameterParams {
    /// Declared parameter identifier to remove when unreferenced.
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BindParameterParams {
    /// Binding target `<record_id>.<field_path>` (alternative to `record_id` + `field`).
    #[serde(default)]
    pub target: Option<String>,
    /// Program record (or created feature) ID when specifying `field`.
    #[serde(default)]
    pub record_id: Option<String>,
    /// Field path inside the record's parameters (e.g. `width`, `constraints[2].value`).
    #[serde(default)]
    pub field: Option<String>,
    /// Expression to bind to the target; omit or pass `null` to unbind.
    #[serde(default)]
    pub expr: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParameterEntryInfo {
    pub name: String,
    pub expr: String,
    pub value: f64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveParameterInfo {
    pub removed: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BindParameterInfo {
    pub target: String,
    pub expr: Option<String>,
    pub value: Option<f64>,
    pub bound: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BindingEntryInfo {
    pub target: String,
    pub expr: String,
    pub value: f64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveParametersInfo {
    pub parameters: Vec<ParameterEntryInfo>,
    pub bindings: Vec<BindingEntryInfo>,
}

/// One configuration entry reported by `doc.set_configuration` and `observe.configurations`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigurationEntryInfo {
    pub name: String,
    pub parameters: std::collections::BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub active: bool,
}

/// Result of `doc.remove_configuration`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveConfigurationInfo {
    pub removed: String,
    pub was_active: bool,
}

/// Result of `doc.activate_configuration`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivateConfigurationInfo {
    pub active: String,
    pub parameters: std::collections::BTreeMap<String, f64>,
    pub bindings: std::collections::BTreeMap<String, f64>,
}

/// Result of `observe.configurations`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveConfigurationsInfo {
    pub active: Option<String>,
    pub configurations: Vec<ConfigurationEntryInfo>,
}

pub(super) fn observe(commands: &mut Vec<Command>) {
    commands.extend([
        command::<NoParams, ObserveConfigurationsInfo>(
            "observe.configurations",
            "Read declared parameter configurations and the active configuration name",
            "Inspect configurations",
            Group::Observe,
            None,
            |ctx, _| {
                let active = ctx.session.active_configuration().map(str::to_owned);
                let configurations = ctx
                    .session
                    .configurations()
                    .iter()
                    .map(|(name, config)| ConfigurationEntryInfo {
                        name: name.clone(),
                        parameters: config.parameters.clone(),
                        description: config.description.clone(),
                        active: active.as_deref() == Some(name.as_str()),
                    })
                    .collect();
                Ok(ObserveConfigurationsInfo {
                    active,
                    configurations,
                })
            },
        )
        .off_tile(),
        command::<NoParams, ObserveParametersInfo>(
            "observe.parameters",
            "Read declared document parameters, evaluated scalar values, and record bindings",
            "Inspect parameters",
            Group::Observe,
            None,
            |ctx, _| {
                let parameters = ctx
                    .session
                    .parameters()
                    .iter()
                    .map(|(name, expr)| ParameterEntryInfo {
                        name: name.clone(),
                        expr: expr.clone(),
                        value: ctx
                            .session
                            .evaluated_parameters()
                            .get(name)
                            .copied()
                            .unwrap_or(0.0),
                    })
                    .collect();
                let bindings = ctx
                    .session
                    .bindings()
                    .iter()
                    .map(|(target, expr)| BindingEntryInfo {
                        target: target.clone(),
                        expr: expr.clone(),
                        value: ctx
                            .session
                            .evaluated_bindings()
                            .get(target)
                            .copied()
                            .unwrap_or(0.0),
                    })
                    .collect();
                Ok(ObserveParametersInfo {
                    parameters,
                    bindings,
                })
            },
        )
        .off_tile(),
    ]);
}

pub(super) fn edit(commands: &mut Vec<Command>) {
    commands.extend([
        command::<SetParameterParams, ParameterEntryInfo>(
            "doc.set_parameter",
            "Create or update a named document parameter expression and rebuild bound features",
            "Set parameter",
            Group::Modify,
            None,
            |ctx, params| {
                let value = ctx
                    .session
                    .set_parameter(ctx.registry, &params.name, &params.expr)
                    .map_err(CommandError::Refused)?;
                let expr = ctx
                    .session
                    .parameters()
                    .get(&params.name)
                    .cloned()
                    .unwrap_or_else(|| params.expr.trim().to_owned());
                Ok(ParameterEntryInfo {
                    name: params.name,
                    expr,
                    value,
                })
            },
        )
        .off_tile(),
        command::<RemoveParameterParams, RemoveParameterInfo>(
            "doc.remove_parameter",
            "Remove an unreferenced named document parameter",
            "Remove parameter",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .remove_parameter(&params.name)
                    .map_err(CommandError::Refused)?;
                Ok(RemoveParameterInfo {
                    removed: params.name,
                })
            },
        )
        .off_tile(),
        command::<BindParameterParams, BindParameterInfo>(
            "doc.bind_parameter",
            "Bind or unbind a document record parameter field to an expression",
            "Bind parameter",
            Group::Modify,
            None,
            |ctx, params| {
                let raw_target = match (params.target, params.record_id, params.field) {
                    (Some(target), None, None) => target,
                    (None, Some(record_id), Some(field)) => {
                        if record_id.trim().is_empty() || field.trim().is_empty() {
                            return Err(CommandError::Refused(
                                "`record_id` and `field` must be non-empty".to_owned(),
                            ));
                        }
                        format!("{}.{}", record_id.trim(), field.trim())
                    }
                    _ => {
                        return Err(CommandError::Refused(
                            "specify either `target` or both `record_id` and `field`".to_owned(),
                        ));
                    }
                };
                let (target, value) = ctx
                    .session
                    .bind_parameter(ctx.registry, &raw_target, params.expr.as_deref())
                    .map_err(CommandError::Refused)?;
                let bound = value.is_some();
                let expr = if bound {
                    ctx.session.bindings().get(&target).cloned()
                } else {
                    None
                };
                Ok(BindParameterInfo {
                    target,
                    expr,
                    value,
                    bound,
                })
            },
        )
        .off_tile(),
        command::<SetConfigurationParams, ConfigurationEntryInfo>(
            cadio_model::commands::SET_CONFIGURATION,
            "Create or update a named parameter configuration",
            "Set configuration",
            Group::Modify,
            None,
            |ctx, params| {
                let name = params.name.trim().to_owned();
                ctx.session
                    .set_configuration(
                        ctx.registry,
                        &name,
                        params.parameters,
                        params.description.as_deref(),
                    )
                    .map_err(CommandError::Refused)?;
                let stored = ctx
                    .session
                    .configurations()
                    .get(&name)
                    .cloned()
                    .unwrap_or_default();
                let active = ctx.session.active_configuration() == Some(name.as_str());
                Ok(ConfigurationEntryInfo {
                    name,
                    parameters: stored.parameters,
                    description: stored.description,
                    active,
                })
            },
        )
        .off_tile(),
        command::<RemoveConfigurationParams, RemoveConfigurationInfo>(
            cadio_model::commands::REMOVE_CONFIGURATION,
            "Remove a named parameter configuration",
            "Remove configuration",
            Group::Modify,
            None,
            |ctx, params| {
                let name = params.name.trim().to_owned();
                let was_active = ctx
                    .session
                    .remove_configuration(ctx.registry, &name)
                    .map_err(CommandError::Refused)?;
                Ok(RemoveConfigurationInfo {
                    removed: name,
                    was_active,
                })
            },
        )
        .off_tile(),
        command::<ActivateConfigurationParams, ActivateConfigurationInfo>(
            cadio_model::commands::ACTIVATE_CONFIGURATION,
            "Activate a named parameter configuration and rebuild dependent features",
            "Activate configuration",
            Group::Modify,
            None,
            |ctx, params| {
                let name = params.name.trim().to_owned();
                let evaluated = ctx
                    .session
                    .activate_configuration(ctx.registry, &name)
                    .map_err(CommandError::Refused)?;
                Ok(ActivateConfigurationInfo {
                    active: name,
                    parameters: evaluated.parameters,
                    bindings: evaluated.bindings,
                })
            },
        )
        .off_tile(),
    ]);
}
