//! ELY Orthographic Industrial (`ely-nsh-base`) pilot wrappers bridged to Cadio's
//! command registry, `nsh-ui-sdk` semantic agent controls, and handle tracking.
use super::*;
use crate::session::params::ParamRow;
use ely_nsh_base::{BadgeVariant, ButtonVariant, NumberFieldVariant, NumberRange, Size};

pub(in super::super) fn status_badge(
    label: impl Into<SharedString>,
    variant: BadgeVariant,
    size: Size,
) -> View {
    view().flex_shrink_0().child(
        ely_nsh_base::badge()
            .label(label.into())
            .variant(variant)
            .size(size),
    )
}

pub(in super::super) fn command_button(
    w: Window,
    name: impl Into<String>,
    label: impl Into<String>,
    command: &str,
    params: Value,
    variant: ButtonVariant,
) -> View {
    let name = name.into();
    let label = label.into();
    let id = command.to_owned();
    let allowed = computed({
        let id = id.clone();
        let params = params.clone();
        move || {
            w.command_context.get();
            w.read(|s| s.control_available(&id, Some(&params)))
        }
    });
    let parts = use_button_parts(
        ButtonPartsConfig::new(format!("cadio.{name}"), label.clone(), {
            let id = id.clone();
            let params = params.clone();
            move || {
                if !allowed.get_untracked() {
                    return Err("command is unavailable".into());
                }
                w.run(&id, params.clone())
            }
        })
        .disabled_fn(move || !allowed.get()),
    );
    let btn = ely_nsh_base::button()
        .label(label)
        .variant(variant)
        .size(Size::Small)
        .disabled(move || !allowed.get())
        .on_press(move || {
            let _ = parts.press();
        });
    named(w, name, Some(id), Some(params), view().child(btn))
}

pub(super) fn task_number_field(
    w: Window,
    key: String,
    label: String,
    integer: bool,
    row: ParamRow,
) -> View {
    let initial = w.read(|s| {
        s.task
            .as_ref()
            .and_then(|task| task.params.get(&key))
            .and_then(Value::as_f64)
            .unwrap_or(row.value as f64)
    });
    let num = signal(initial);
    let last_sent = stored(initial);

    let key_sync = key.clone();
    effect(move || {
        w.changed.get();
        let next = w.read(|s| {
            s.task
                .as_ref()
                .and_then(|task| task.params.get(&key_sync))
                .and_then(Value::as_f64)
        });
        if let Some(v) = next
            && (untracked(|| num.get()) - v).abs() > 1e-6
        {
            last_sent.replace(v);
            num.set(v);
        }
    });

    let key_write = key.clone();
    effect(move || {
        let next = num.get();
        if (last_sent.get() - next).abs() > 1e-6 {
            last_sent.replace(next);
            let _ = w.run("ui.task_param", json!({"key": key_write, "value": next}));
        }
    });

    let range = NumberRange::new(
        row.min as f64,
        row.max as f64,
        if integer { 1.0 } else { 0.5 },
    );
    let unit = w.read(|s| s.session().unit().as_str().to_owned());
    let field = nsh_ui_sdk::ely_number_field(label, num, range).map(move |el| {
        let el = el.variant(NumberFieldVariant::Stepper).size(Size::Small);
        if integer {
            el
        } else {
            el.units(vec![SharedString::from(unit)])
        }
    });
    view().test_id(&format!("task:field:{key}")).child(field)
}
