//! Named controls.
//!
//! Every addressable control publishes its painted bounds under a stable name
//! for the frame it was drawn in. A person, a test and a remote caller use the
//! same names, which is what lets an agent drive the interface without pixels
//! (`docs/adr/0003-agent-native-command-surface.md`).

use std::cell::RefCell;
use std::collections::BTreeMap;

use gpui_kit::*;
use serde_json::Value;

use crate::session::HandleInfo;

/// What a frame published about one named control.
#[derive(Clone, Debug)]
pub struct Named {
    pub bounds: Bounds<Pixels>,
    /// The command the control runs, when it runs one. A control without a
    /// command is furniture, and an agent is told so rather than being allowed
    /// to press something that does nothing.
    pub command: Option<&'static str>,
    /// What that control sends when pressed, which is what a click sends.
    pub params: Value,
    /// Whether the control can be pressed right now. A disabled control still
    /// says what it would run, so a caller learns why nothing happened.
    pub enabled: bool,
}

/// Handles published during the current frame, cleared at the start of each one.
#[derive(Default)]
pub struct Handles {
    frame: RefCell<BTreeMap<SharedString, Named>>,
}

impl Global for Handles {}

pub fn init(cx: &mut App) {
    cx.set_global(Handles::default());
}

/// Forgets the previous frame's handles. Called once at the top of the root
/// render, before any pane is built.
pub fn begin_frame(cx: &mut App) {
    cx.global_mut::<Handles>().frame.borrow_mut().clear();
}

fn record(
    name: SharedString,
    bounds: Bounds<Pixels>,
    command: Option<&'static str>,
    params: Value,
    enabled: bool,
    cx: &mut App,
) {
    cx.global_mut::<Handles>().frame.borrow_mut().insert(
        name,
        Named {
            bounds,
            command,
            params,
            enabled,
        },
    );
}

/// Wraps exactly one control so its bounds are published under `name`.
///
/// The name is also the element id, so a headless test can find and click the
/// same control an agent names.
pub fn named(name: impl Into<SharedString>, control: impl IntoElement) -> Stateful<Div> {
    labelled(name, None, Value::Null, true, control)
}

/// Like [`named`], for a control that runs a command: the name, the rectangle
/// and the command travel together, so a caller can press the control by name
/// (`system.press`) without knowing where it was painted.
pub fn named_command(
    name: impl Into<SharedString>,
    command: &'static str,
    params: Value,
    control: impl IntoElement,
) -> Stateful<Div> {
    labelled(name, Some(command), params, true, control)
}

/// A control that runs a command but cannot run it right now: it still says what
/// it would do, and pressing it is refused with a reason.
pub fn named_disabled(
    name: impl Into<SharedString>,
    command: &'static str,
    params: Value,
    control: impl IntoElement,
) -> Stateful<Div> {
    labelled(name, Some(command), params, false, control)
}

fn labelled(
    name: impl Into<SharedString>,
    command: Option<&'static str>,
    params: Value,
    enabled: bool,
    control: impl IntoElement,
) -> Stateful<Div> {
    let name = name.into();
    div().id(name.clone()).child(
        div()
            .on_children_prepainted(move |bounds, _window, cx| {
                if let Some(bounds) = bounds.first() {
                    record(name.clone(), *bounds, command, params.clone(), enabled, cx);
                }
            })
            .child(control),
    )
}

/// Attach a name to a div without adding a layout wrapper: the name and the
/// recorded bounds describe the element's own children box. Use this for panes
/// and cards, where a wrapper would change how the layout treats them.
pub fn named_div(name: impl Into<SharedString>, element: Div) -> Stateful<Div> {
    let name = name.into();
    element
        .on_children_prepainted({
            let name = name.clone();
            move |bounds, _window, cx| {
                let Some(union) = bounds.iter().copied().reduce(|a, b| a.union(&b)) else {
                    return;
                };
                record(name.clone(), union, None, Value::Null, true, cx);
            }
        })
        .id(name)
}

/// Like [`named`], for a pane that must keep its flex behaviour: the name is
/// attached to a wrapper that takes the pane's share of the layout.
pub fn pane(name: impl Into<SharedString>, control: impl IntoElement) -> Stateful<Div> {
    let name = name.into();
    div()
        .id(name.clone())
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .on_children_prepainted(move |bounds, _window, cx| {
                    if let Some(bounds) = bounds.first() {
                        record(name.clone(), *bounds, None, Value::Null, true, cx);
                    }
                })
                .child(control),
        )
}

/// Every handle published in the last completed frame, in name order.
pub fn snapshot(cx: &App) -> Vec<HandleInfo> {
    cx.global::<Handles>()
        .frame
        .borrow()
        .iter()
        .map(|(name, named)| HandleInfo {
            name: name.to_string(),
            x: f32::from(named.bounds.origin.x),
            y: f32::from(named.bounds.origin.y),
            width: f32::from(named.bounds.size.width),
            height: f32::from(named.bounds.size.height),
            command: named.command.map(str::to_owned),
            params: Some(named.params.clone()),
            enabled: named.enabled,
        })
        .collect()
}
