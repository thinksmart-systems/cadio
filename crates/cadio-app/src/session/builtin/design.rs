use super::*;

/// A part whose statement the window wants to open.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignSourceParams {
    /// The part the finding is about.
    pub part: String,
}

/// Where a part's first statement is written.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DesignSourceInfo {
    pub part: String,
    /// `file:line`, when the program names one.
    pub source: Option<String>,
}

/// A value to change in a design source.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignEditParams {
    /// The source file to edit.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// The part the feature belongs to.
    pub part: String,
    /// The feature's id, as written in the source.
    pub feature: String,
    /// The literal to replace, exactly as written.
    pub from: String,
    /// Which occurrence of it, counted from zero through the statement. A statement can carry the
    /// same number twice — a wall 0.6 below and 0.6 above — and a picked face names which one.
    #[serde(default)]
    pub nth: Option<usize>,
    /// What to write in its place.
    pub to: String,
}

/// A statement to add to a design source: the part, the identity it takes, and the Rust expression
/// that builds the command.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignAppendParams {
    /// The source file to edit.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// The part the statement belongs to.
    pub part: String,
    /// The identity the statement declares, as its first argument.
    pub id: String,
    /// The command it builds, as a Rust expression in the file's own vocabulary.
    pub command: String,
}

/// A statement the window can add for a person, and the statement it follows.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignAddParams {
    /// The source file to edit.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// The part the statement belongs to.
    pub part: String,
    /// The statement it follows, which is also the body it acts on.
    pub after: String,
    /// Which statement: `shell` hollows the body, `fillet` rounds its top edges, `join` unions the
    /// part's last two bodies.
    pub statement: String,
    /// The statement's own quantity — a wall, a radius — when the person chose one. Absent means the
    /// window's default for that statement.
    #[serde(default)]
    pub amount: Option<f64>,
}

/// An identity to rename, everywhere the source names it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignRenameParams {
    /// The source file to edit.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// The identity as it is written now.
    pub from: String,
    /// The identity it takes.
    pub to: String,
}

/// What an undo took back: the design source the window wrote, or the document.
#[derive(Debug, Serialize, JsonSchema)]
pub struct UndoInfo {
    /// `source` when a source file was restored, `document` when the document was.
    pub undone: String,
}

/// What an edit did.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DesignEditInfo {
    /// The file that changed.
    pub path: String,
    /// Whether the literal was found and replaced.
    pub changed: bool,
}

/// A design project to open: the directory holding its `Cadio.toml`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignOpenParams {
    /// The project directory. Absent means the directory the window was started in, which is
    /// what the palette offers when nobody has typed a path.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Where the builder keeps the bodies it has already built. Absent means a build from
    /// scratch, which is what a first look wants; a caller that passes a directory gets an
    /// incremental run and reads how much of it was answered in `notes`.
    #[serde(default)]
    pub cache: Option<String>,
    /// Explicit confirmation that the caller trusts and authorizes executing the `builder`
    /// program declared in `Cadio.toml`. Required the first time a project directory or
    /// builder command is opened in a session.
    #[serde(default)]
    pub trust_builder: bool,
    /// Optional exact `builder` command string shown to the user in a confirmation prompt.
    /// When provided alongside `trust_builder: true`, `design.open` refuses if `Cadio.toml`
    /// changed before confirmation completed.
    #[serde(default)]
    pub trusted_builder: Option<String>,
}

/// Which of a statement's numbers is the one a parameter states.
///
/// A statement can carry the same number twice — a wall `0.6` below and `0.6` above — so the
/// value alone does not say which one a face is. A statement that names its parameter
/// (`width: 120.0`) says where the number is; `body_command(width, height, below, above)` writes
/// the four in that order; anything else falls back to the first number that reads as the value.
fn pick_index(
    statement: &str,
    spans: &[(usize, &str)],
    parameter: &str,
    value: f64,
) -> Option<usize> {
    let reads = |index: usize| {
        spans
            .get(index)
            .and_then(|(_, text)| text.parse::<f64>().ok())
            .is_some_and(|number| (number - value).abs() < 1e-9)
    };
    if let Some(at) = statement.find(&format!("{parameter}:")) {
        let after = at + parameter.len();
        if let Some(index) = spans.iter().position(|(start, _)| *start > after)
            && reads(index)
        {
            return Some(index);
        }
    }
    if let Some(call) = statement.find("body_command(") {
        let inside: Vec<usize> = spans
            .iter()
            .enumerate()
            .filter(|(_, (start, _))| *start > call)
            .map(|(index, _)| index)
            .collect();
        let position = match parameter {
            "width" => 0,
            "height" => 1,
            "below" => 2,
            _ => 3,
        };
        if let Some(&index) = inside.get(position)
            && reads(index)
        {
            return Some(index);
        }
    }
    spans
        .iter()
        .enumerate()
        .find(|(index, _)| reads(*index))
        .map(|(index, _)| index)
}

/// A picked face, and the number behind it in the design source.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignPickParams {
    /// The entity the pointer picked. Absent means the face the window has under the pointer.
    #[serde(default)]
    pub entity: Option<String>,
    /// Which face of that entity. Absent means the face under the pointer.
    #[serde(default)]
    pub index: Option<usize>,
}

/// What a picked face turned out to be written as.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DesignPickInfo {
    pub part: String,
    pub feature: String,
    /// Where the statement is written.
    pub source: String,
    /// The statement's own text, read from the file.
    pub statement: String,
    /// The parameter the face belongs to: `width`, `height`, `below` or `above`.
    pub parameter: String,
    /// The literal in that statement as written, ready to be replaced.
    pub literal: String,
    /// Which of the statement's numbers it is, counted from zero: a statement can carry the same
    /// number twice, and this is what keeps "the top face" from editing the bottom one.
    pub index: usize,
}

/// What a design project holds, and what its check said.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DesignProjectInfo {
    /// The parts the program names, in order.
    pub parts: Vec<String>,
    /// The check's header: kernel, unit and tolerance.
    pub header: String,
    /// The run's status: `passed`, `findings` or `run_failed`.
    pub status: String,
    /// One line per finding, as the project printed it.
    pub findings: Vec<DesignFindingInfo>,
    /// What the builder said while it worked: how many features it built and how many the
    /// body cache answered.
    pub notes: String,
}

/// One line of a design's check.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DesignFindingInfo {
    pub kind: String,
    pub subject: String,
    pub entity: String,
    pub value: String,
    pub outcome: String,
    /// Where the feature's statement is, when the program names it.
    pub source: Option<String>,
}

/// What the shell reads from an opened project.
/// Open a design project and show it: its program is replayed into the session, so the viewport
/// shows the parts the check measures and a picked face is a face of a body the source wrote.
fn open_design_project(
    registry: &crate::session::Registry,
    session: &mut Session,
    dir: &std::path::Path,
    cache: Option<&std::path::Path>,
) -> Result<crate::session::design::Project, CommandError> {
    let (name, builder) = crate::session::design::inspect_builder(dir)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    if !session.is_design_builder_trusted(dir, &builder) {
        return Err(CommandError::Refused(format!(
            "untrusted design project `{name}`: opening {} executes builder \
             `{builder}`; pass trust_builder: true to trust and run it",
            dir.display()
        )));
    }
    let mut project = crate::session::design::open_with_verified_builder(dir, cache, &builder)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    // The program is shown when the window can replay it. A record it cannot run — one this build
    // does not know, or one the kernel refuses — leaves the pane with the check's answer and says
    // why the viewport is empty, rather than refusing a project whose rules are perfectly good.
    let mut shown = match crate::session::program::replay(registry, &project.document) {
        Ok(shown) => shown,
        Err(error) => {
            let note = format!("not shown in the viewport: {error}");
            project.notes = format!("{}\n{note}", project.notes.trim());
            let mut empty = Session::new();
            empty.set_design_replay_note(Some(note));
            empty
        }
    };
    shown.inherit_trusted_design_builders(session);
    shown.set_recording(false);
    shown.set_design(project.clone());
    // Replaying after a source change must preserve the other edits of this project,
    // without carrying any file undo or source location across project boundaries.
    let same_project = session.design().is_some_and(|previous| {
        previous.dir == project.dir
            || previous
                .dir
                .canonicalize()
                .is_ok_and(|dir| project.dir.canonicalize().is_ok_and(|other| dir == other))
    });
    if same_project {
        // Reloading a source edit keeps the current view of the geometry. Topological
        // picks still belong to the previous replay and must be resolved again.
        let view = session.view();
        *shown.view_mut().camera_mut() = *view.camera();
        shown
            .view_mut()
            .set_viewport(view.viewport().width, view.viewport().height);
        if let Some((file, line, _)) = session.design_reveal() {
            shown.reveal_source(&format!("{file}:{line}"));
        }
        shown.design_history = std::mem::take(&mut session.design_history);
    }
    *session = shown;
    Ok(project)
}

fn design_info(project: &crate::session::design::Project) -> DesignProjectInfo {
    let status = match project.status {
        crate::session::design::RunStatus::Passed => "passed",
        crate::session::design::RunStatus::Findings => "findings",
        crate::session::design::RunStatus::RunFailed => "run_failed",
    };
    DesignProjectInfo {
        parts: project.parts(),
        header: project.header.clone(),
        status: status.to_owned(),
        findings: project
            .findings
            .iter()
            .map(|finding| DesignFindingInfo {
                kind: finding.kind.clone(),
                subject: finding.subject.clone(),
                entity: finding.entity.clone(),
                value: finding.value.clone(),
                outcome: finding.outcome.clone(),
                source: project.source_of(&finding.entity),
            })
            .collect(),
        notes: project.notes.clone(),
    }
}

/// A feature identity the source does not already use: `shell`, then `shell2`, `shell3`, …
fn unique_feature_id(source: &str, base: &str) -> String {
    let taken = |candidate: &str| source.contains(&format!(".feature(\"{candidate}\""));
    if !taken(base) {
        return base.to_owned();
    }
    for suffix in 2.. {
        let candidate = format!("{base}{suffix}");
        if !taken(&candidate) {
            return candidate;
        }
    }
    unreachable!("a free suffix exists")
}

/// Write one statement into a design source, reload the project, and keep the old text for undo.
///
/// Both `design.append` (a caller supplies the Rust expression) and `design.add` (the window picks a
/// statement a person asked for) go through this, so the reload and the undo are one code path.
fn write_statement(
    ctx: &mut CallCtx<'_>,
    path: &std::path::Path,
    part: &str,
    id: &str,
    command: &str,
) -> Result<DesignEditInfo, CommandError> {
    let source = std::fs::read_to_string(path)
        .map_err(|error| CommandError::Refused(format!("{}: {error}", path.display())))?;
    let appended = cadio_design::append_feature(&source, part, id, command)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    crate::session::program::atomic_write(path, appended.as_bytes())
        .map_err(|error| CommandError::Refused(format!("{}: {error}", path.display())))?;
    if let Some(root) = path.parent().and_then(crate::session::design::find_project) {
        // The project was opened with a cache or without one; a reload keeps what it was opened
        // with, so adding a statement does not throw the built bodies away.
        let cache = ctx
            .session
            .design()
            .and_then(|project| project.cache.clone());
        open_design_project(ctx.registry, ctx.session, &root, cache.as_deref())?;
    }
    // The reload replaces the session, so the text before the append is kept by the session that
    // came back: one undo takes the statement back out.
    ctx.session
        .push_design_undo(path.to_path_buf(), source.clone());
    Ok(DesignEditInfo {
        path: path.display().to_string(),
        changed: appended != source,
    })
}

pub(super) fn projects(commands: &mut Vec<Command>) {
    commands.extend([
        command::<DesignPickParams, DesignPickInfo>(
            "design.pick",
            "Say which statement a picked face is written in, and which of its numbers is the face",
            "Pick a face",
            Group::Document,
            None,
            |ctx, params| {
                if let Some(note) = ctx.session.design_replay_note() {
                    return Err(CommandError::Refused(format!(
                        "the window cannot show this project's program, so there is no face to \
                         pick: {note}"
                    )));
                }
                let entity = match &params.entity {
                    Some(entity) => entity.clone(),
                    None => ctx
                        .session
                        .view()
                        .selection()
                        .preselect()
                        .or_else(|| ctx.session.view().selection().picks().first())
                        .map(|pick| pick.entity.to_string())
                        .ok_or_else(|| {
                            CommandError::Refused(
                                "nothing is picked, so there is no face to read".to_owned(),
                            )
                        })?,
                };
                let index = match params.index {
                    Some(index) => index,
                    None => ctx
                        .session
                        .view()
                        .selection()
                        .preselect()
                        .filter(|pick| pick.kind == cadio_viewer::PickKind::Face && pick.entity.to_string() == entity)
                        .map(|pick| pick.index)
                        .ok_or_else(|| {
                            CommandError::Refused(format!(
                                "`{entity}` is named but no face of it is picked: pick a face, or \
                                 name one"
                            ))
                        })?,
                };
                let project = ctx
                    .session
                    .design()
                    .ok_or_else(|| CommandError::Refused("no design project is open".to_owned()))?;
                let mut record = project
                    .document
                    .program
                    .iter()
                    .find(|record| record.id == entity)
                    .ok_or_else(|| {
                        CommandError::Refused(format!(
                            "`{entity}` is not a statement of this design: the design source wrote \
                             the parts the program names, and this is not one of them"
                        ))
                    })?;
                // A face belongs to a number only when the statement is a box: its six sides are
                // its four parameters. A profile's face is a piece of an outline, and a boolean's
                // face is made from one of its operands' surfaces, so the pick descends to the
                // statement that surface came from before it says a face has no number.
                let boolean_of = |record: &cadio_model::Record| {
                    let operand = |key: &str| {
                        record
                            .params
                            .get(key)
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_owned)
                    };
                    match (operand("a"), operand("b")) {
                        (Some(a), Some(b)) => Some((a, b)),
                        _ => None,
                    }
                };
                if record.command != cadio_model::commands::CREATE_BODY
                    && let Some((a, b)) = boolean_of(record)
                {
                    match ctx.session.face_owner(&entity, index) {
                        Some(owner) => {
                            record = project
                                .document
                                .program
                                .iter()
                                .find(|record| record.id == owner)
                                .ok_or_else(|| {
                                    CommandError::Refused(format!(
                                        "the face belongs to `{owner}`, which the program does not \
                                         hold: the source and the program disagree"
                                    ))
                                })?;
                        }
                        None => {
                            return Err(CommandError::Refused(format!(
                                "face {index} of `{entity}` lies on neither `{a}` nor `{b}`, the \
                                 bodies `{}` combined, so no statement states its number",
                                record.command
                            )));
                        }
                    }
                }
                let at = record.at.clone().ok_or_else(|| {
                    CommandError::Refused(format!("`{entity}` carries no source location"))
                })?;
                if record.command != cadio_model::commands::CREATE_BODY {
                    return Err(CommandError::Refused(format!(
                        "`{}` was built by `{}`, which states a shape rather than a box's \
                         sides: point at a box to pick one of its numbers",
                        record.id, record.command
                    )));
                }
                let normal = ctx.session.picked_face_normal(&entity, index).ok_or_else(|| {
                    CommandError::Refused(format!(
                        "face {index} of `{entity}` is not a plane of the feature's body: a curved \
                         or missing face has no parameter behind it"
                    ))
                })?;
                let parameter = if normal.z.abs() >= 0.999 {
                    if normal.z > 0.0 { "above" } else { "below" }
                } else if normal.x.abs() >= 0.999 {
                    "width"
                } else if normal.y.abs() >= 0.999 {
                    "height"
                } else {
                    return Err(CommandError::Refused(format!(
                        "face {index} of `{entity}` is tilted, and no parameter of a box states a \
                         tilted face"
                    )));
                };
                let value = record
                    .params
                    .get(parameter)
                    .and_then(serde_json::Value::as_f64)
                    .ok_or_else(|| {
                        CommandError::Refused(format!(
                            "`{entity}` states no `{parameter}`, so the face has no number of its \
                             own: it was built by `{}`",
                            record.command
                        ))
                    })?;
                let path = project.dir.join(&at.file);
                let text = std::fs::read_to_string(&path).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", path.display()))
                })?;
                // The statement the face belongs to, which is the picked record unless a boolean
                // sent the pick down to an operand.
                let feature_id = record.id.clone();
                let (part, feature) = feature_id.split_once('/').map_or(
                    (feature_id.as_str(), feature_id.as_str()),
                    |(part, feature)| (part, feature),
                );
                // The whole statement, not the line it starts on: a formatter wraps a long call,
                // and a number on the second line is still that statement's number.
                let statement = match cadio_design::locate(&text, part, feature) {
                    Ok(found) => text[found.start..found.end].to_owned(),
                    Err(_) => text
                        .lines()
                        .nth(at.line.saturating_sub(1) as usize)
                        .unwrap_or_default()
                        .trim()
                        .to_owned(),
                };
                let spans = crate::session::design::literal_spans(&statement);
                let index = pick_index(&statement, &spans, parameter, value).ok_or_else(|| {
                    CommandError::Refused(format!(
                        "`{parameter}` is {value} in the program, and no literal on that line \
                         reads as it: the source and the program disagree"
                    ))
                })?;
                let literal = spans[index].1.to_owned();
                ctx.session.reveal_source(&at.to_string());
                Ok(DesignPickInfo {
                    part: part.to_owned(),
                    feature: feature_id,
                    source: at.to_string(),
                    statement,
                    parameter: parameter.to_owned(),
                    literal,
                    index,
                })
            },
        )
        .off_tile(),
        command::<DesignOpenParams, DesignProjectInfo>(
            "design.open",
            "Open a design project and read its check",
            "Open design",
            Group::Document,
            None,
            |ctx, params| {
                let dir = match &params.path {
                    Some(path) => std::path::PathBuf::from(path),
                    None => std::env::current_dir().map_err(|error| {
                        CommandError::Refused(format!("no working directory: {error}"))
                    })?,
                };
                if params.trust_builder {
                    let (_, builder) = crate::session::design::inspect_builder(&dir)
                        .map_err(|error| CommandError::Refused(error.to_string()))?;
                    if let Some(expected) = &params.trusted_builder
                        && expected != &builder
                    {
                        return Err(CommandError::Refused(format!(
                            "Cadio.toml builder changed since confirmation prompt \
                             (expected `{expected}`, found `{builder}`); re-confirm trust"
                        )));
                    }
                    ctx.session.trust_design_builder(&dir, builder);
                }
                let project = open_design_project(
                    ctx.registry,
                    ctx.session,
                    &dir,
                    params.cache.as_ref().map(std::path::Path::new),
                )?;
                Ok(design_info(&project))
            },
        )
        .off_tile(),
        command::<NoParams, Option<DesignProjectInfo>>(
            "observe.design",
            "Read the design project the window holds",
            "Observe design",
            Group::Observe,
            None,
            |ctx, _| Ok(ctx.session.design().map(design_info)),
        )
        .off_tile(),
        command::<DesignSourceParams, DesignSourceInfo>(
            "design.open_source",
            "Say where a part's first statement is written",
            "Open source",
            Group::Document,
            None,
            |ctx, params| {
                let project = ctx
                    .session
                    .design()
                    .ok_or_else(|| CommandError::Refused("no project is open".to_owned()))?;
                let source = project.source_of(&params.part).or_else(||project.source_for_part(&params.part));
                if let Some(source) = &source {
                    ctx.session.reveal_source(source);
                }
                Ok(DesignSourceInfo {
                    part: params.part.clone(),
                    source,
                })
            },
        )
        .off_tile(),
        command::<NoParams, DesignProjectInfo>(
            "design.fixture_project",
            "Open the repository's fixture design project",
            "Design fixture",
            Group::System,
            None,
            |ctx, _| {
                // The repository's own fixture project, opened through the same path a person
                // uses: its builder is a crate, so the program and the answer are real.
                let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../fixtures/design/ereader");
                let (_, builder) = crate::session::design::inspect_builder(&dir)
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                ctx.session.trust_design_builder(&dir, builder);
                let project = open_design_project(ctx.registry, ctx.session, &dir, None)?;
                Ok(design_info(&project))
            },
        )
        .off_tile(),
        command::<DesignEditParams, DesignEditInfo>(
            "design.edit",
            "Change one value in a design source and reload the project",
            "Edit design",
            Group::Document,
            None,
            |ctx, params| {
                let path = std::path::Path::new(&params.path);
                let source = std::fs::read_to_string(path).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", path.display()))
                })?;
                let edited = match params.nth {
                    Some(nth) => cadio_design::replace_literal_at(
                        &source,
                        &params.part,
                        &params.feature,
                        nth,
                        &params.from,
                        &params.to,
                    ),
                    None => cadio_design::replace_literal(
                        &source,
                        &params.part,
                        &params.feature,
                        &params.from,
                        &params.to,
                    ),
                }
                .map_err(|error| CommandError::Refused(error.to_string()))?;
                crate::session::program::atomic_write(path, edited.as_bytes()).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", path.display()))
                })?;
                // The edit answers with the project reloaded, so a window shows the new
                // numbers rather than the ones it had before the file changed. The project
                // root is the directory holding `Cadio.toml`, which is above the source file.
                if let Some(root) = path.parent().and_then(crate::session::design::find_project) {
                    // The project was opened with a cache or without one; a reload keeps what it
                    // was opened with, so an edit does not throw the built bodies away.
                    let cache = ctx
                        .session
                        .design()
                        .and_then(|project| project.cache.clone());
                    open_design_project(ctx.registry, ctx.session, &root, cache.as_deref())?;
                }
                // The reload replaces the session, so the text before the edit is kept by the
                // session that came back: an undo is for what the window did, and the window is
                // the session that is open now.
                if edited != source {
                    ctx.session
                        .push_design_undo(path.to_path_buf(), source.clone());
                }
                Ok(DesignEditInfo {
                    path: params.path.clone(),
                    changed: edited != source,
                })
            },
        )
        .off_tile(),
        // A person or an agent can add a statement, not only change a number in one: the source is
        // the truth, so the statement is written where a person would have written it, and the
        // project is reloaded so the answer comes back from the check that reads it.
        command::<DesignAppendParams, DesignEditInfo>(
            "design.append",
            "Add one statement to a design source and reload the project",
            "Add a statement",
            Group::Document,
            None,
            |ctx, params| {
                write_statement(
                    ctx,
                    std::path::Path::new(&params.path),
                    &params.part,
                    &params.id,
                    &params.command,
                )
            },
        )
        .off_tile(),
        // The window adds the statements a person asks for, with their defaults, so adding one is a
        // press rather than writing a Rust expression. `design.append` stays for a caller that wants
        // to write the expression itself.
        command::<DesignAddParams, DesignEditInfo>(
            "design.add",
            "Add a statement the window knows how to write",
            "Add",
            Group::Document,
            None,
            |ctx, params| {
                let path = std::path::Path::new(&params.path);
                let source = std::fs::read_to_string(path).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", path.display()))
                })?;
                let id = unique_feature_id(&source, &params.statement);
                let target = format!("{}/{}", params.part, params.after);
                // The quantity the person set, or the window's default for that statement.
                let amount = params.amount.unwrap_or(1.5);
                if !amount.is_finite() || amount <= 0.0 {
                    return Err(CommandError::InvalidParams(format!(
                        "`{amount}` is not a distance a statement can take"
                    )));
                }
                let command = match params.statement.as_str() {
                    // A wall, open at the top; the rule the part declares says whether it is enough.
                    "shell" => format!(
                        "cadio_model::commands::Command::Shell(cadio_model::commands::ShellParams \
                         {{ id: \"{target}\".to_owned(), wall: {amount}, open: Some(\"top\".to_owned()), ..Default::default() }})"
                    ),
                    // The equal-radius fillet our closure has: every top edge, one radius.
                    "fillet" => format!(
                        "cadio_model::commands::Command::Fillet(cadio_model::commands::FilletParams \
                         {{ id: \"{target}\".to_owned(), edges: None, radius: {amount}, ..Default::default() }})"
                    ),
                    // A union of the part's last two bodies, which are the two the part leaves.
                    "join" => {
                        let stated = cadio_design::features(&source, &params.part)
                            .map_err(|error| CommandError::Refused(error.to_string()))?;
                        let (Some(a), Some(b)) = (
                            stated.iter().rev().nth(1),
                            stated.last(),
                        ) else {
                            return Err(CommandError::Refused(format!(
                                "`{}` has {} statements, and a union needs two bodies to combine",
                                params.part,
                                stated.len()
                            )));
                        };
                        format!(
                            "cadio_model::commands::Command::Boolean(cadio_model::commands::BooleanParams \
                             {{ a: \"{}/{a}\".to_owned(), b: \"{}/{b}\".to_owned(), operation: \"union\".to_owned(), fuzzy_tolerance: None, tools: Vec::new() }})",
                            params.part, params.part
                        )
                    }
                    other => {
                        return Err(CommandError::InvalidParams(format!(
                            "`{other}` is not a statement this window writes: it writes `shell`, \
                             `fillet` and `join`"
                        )));
                    }
                };
                write_statement(ctx, path, &params.part, &id, &command)
            },
        )
        .off_tile(),
        // A name is part of the model: renaming it renames every placement, fit and qualified
        // reference with it, or refuses when the name is taken — half a rename is a broken project.
        command::<DesignRenameParams, DesignEditInfo>(
            "design.rename",
            "Rename an identity everywhere the design source names it",
            "Rename",
            Group::Document,
            None,
            |ctx, params| {
                let path = std::path::Path::new(&params.path);
                let source = std::fs::read_to_string(path).map_err(|error| {
                    CommandError::Refused(format!("{}: {error}", path.display()))
                })?;
                let renamed = cadio_design::rename_identity(&source, &params.from, &params.to)
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                // The identity is written in the project file too, as the list of parts the builder
                // builds: a rename that leaves it behind is a project whose builder refuses, so it
                // moves with the source — and both texts are kept, so one undo takes both back.
                let mut snapshot = vec![(path.to_path_buf(), source.clone())];
                let mut manifest_edit = None;
                if let Some(root) = path.parent().and_then(crate::session::design::find_project) {
                    let manifest = root.join("Cadio.toml");
                    if let Ok(text) = std::fs::read_to_string(&manifest) {
                        let listed = cadio_design::rename_entry(&text, &params.from, &params.to)
                            .map_err(|error| CommandError::Refused(error.to_string()))?;
                        snapshot.push((manifest.clone(), text));
                        manifest_edit = Some((manifest, listed));
                    }
                }
                crate::session::program::atomic_write(path, renamed.as_bytes()).map_err(
                    |error| CommandError::Refused(format!("{}: {error}", path.display())),
                )?;
                if let Some((manifest, listed)) = manifest_edit {
                    crate::session::program::atomic_write(&manifest, listed.as_bytes()).map_err(
                        |error| CommandError::Refused(format!("{}: {error}", manifest.display())),
                    )?;
                }
                if let Some(root) = path.parent().and_then(crate::session::design::find_project) {
                    let cache = ctx
                        .session
                        .design()
                        .and_then(|project| project.cache.clone());
                    open_design_project(ctx.registry, ctx.session, &root, cache.as_deref())?;
                }
                ctx.session.push_design_undo_files(snapshot);
                Ok(DesignEditInfo {
                    path: params.path.clone(),
                    changed: renamed != source,
                })
            },
        )
        .off_tile(),
        command::<NoParams, DesignEditInfo>(
            "design.undo",
            "Take back the last edit this window made to a source file",
            "Undo edit",
            Group::Document,
            None,
            |ctx, _| {
                let path = ctx
                    .session
                    .undo_design()
                    .map_err(CommandError::Refused)?;
                if let Some(root) = path.parent().and_then(crate::session::design::find_project) {
                    let cache = ctx
                        .session
                        .design()
                        .and_then(|project| project.cache.clone());
                    open_design_project(ctx.registry, ctx.session, &root, cache.as_deref())?;
                }
                Ok(DesignEditInfo {
                    path: path.to_string_lossy().into_owned(),
                    changed: true,
                })
            },
        )
        .off_tile(),
        // One undo for a person: a source edit the window made is the last thing that changed, so
        // it is what ctrl-z takes back; with no source edit waiting, the document's own undo runs.
        command::<NoParams, UndoInfo>(
            "edit.undo",
            "Take back the last change, from the design source when it wrote one",
            "Undo",
            Group::Document,
            Some("ctrl-z"),
            |ctx, _| {
                let undone = if ctx.session.has_design_undo() {
                    ctx.registry.call("design.undo", json!({}), ctx.session, ctx.ui)?;
                    "source"
                } else if ctx.session.undo() {
                    "document"
                } else {
                    return Err(CommandError::Refused("nothing to undo".to_owned()));
                };
                Ok(UndoInfo { undone: undone.to_owned() })
            },
        )
        .off_tile(),
    ]);
}
