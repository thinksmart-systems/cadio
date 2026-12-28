//! Window-local layout choices. Resizing never changes an explicit dock preference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Model,
    Code,
    Review,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Layout {
    pub browser: bool,
    pub side: bool,
    pub history: bool,
    pub import_history: bool,
    pub left_width: Option<f32>,
    pub right_width: Option<f32>,
}

impl Layout {
    fn for_mode(mode: Mode) -> Self {
        Self {
            browser: mode == Mode::Model,
            side: true,
            history: mode != Mode::Code,
            import_history: false,
            left_width: None,
            right_width: None,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum Sheet {
    #[default]
    Auto,
    Canvas,
    Browser,
    Side,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Workspace {
    layouts: [Layout; 3],
    pub sheet: Sheet,
    pub expanded: bool,
    pub review: bool,
    /// Swiss / Orthographic Industrial Focus mode (collapses Pro chrome for full-bleed viewport).
    pub focus: bool,
    /// Right-hand `PARAMETERS` drawer in Focus mode (collapsed by default).
    pub focus_parameters: bool,
    /// Right-hand `Parts` floating card in Focus mode (collapsed by default).
    pub focus_parts: bool,
    /// Right-hand `History` floating card in Focus mode (collapsed by default).
    pub focus_history: bool,
    /// Bottom-center Swiss Canvas-Native Agent Bar expanded state (`⌘I` / click).
    pub agent_bar_expanded: bool,
    /// Whether the Canvas-Native Agent Bar is refining a proposed patch.
    pub agent_bar_refine: bool,
}

impl Default for Workspace {
    fn default() -> Self {
        Self {
            layouts: [Mode::Model, Mode::Code, Mode::Review].map(Layout::for_mode),
            sheet: Sheet::Auto,
            expanded: false,
            review: false,
            focus: true,
            focus_parameters: false,
            focus_parts: false,
            focus_history: false,
            agent_bar_expanded: false,
            agent_bar_refine: false,
        }
    }
}

impl Workspace {
    pub fn layout_mut(&mut self, mode: Mode) -> &mut Layout {
        &mut self.layouts[mode as usize]
    }
}
