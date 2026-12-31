//! Editing the design source: one statement at a time.
//!
//! The window writes back by replacing a range of the parsed source, never by reprinting the
//! file. Three edits cover what a person does — add a feature, change a literal, remove a
//! statement — and each touches exactly one statement, however many physical lines that
//! statement occupies.

use proc_macro2::LineColumn;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

/// Why an edit could not be applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    /// The source does not parse.
    Unparsable(String),
    /// No part or feature carries that name.
    Missing { what: &'static str, name: String },
    /// The feature is written inside a loop, so one instance has no statement of its own.
    InLoop { name: String, line: usize },
    /// The literal the edit names is not in the statement.
    NoLiteral { name: String, value: String },
    /// The name a rename would take is already in the source.
    Duplicate { name: String },
    /// The parameter is derived from a formula, so it cannot be rewritten as a literal.
    FormulaLocked { expr: String, line: usize },
    /// The parameter is emitted inside a loop, so one instance has no statement of its own.
    LoopLocked { expr: String, loop_line: usize },
    /// The replacement value is not a valid finite scalar.
    InvalidValue(String),
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditError::Unparsable(reason) => write!(f, "the source does not parse: {reason}"),
            EditError::Missing { what, name } => write!(f, "no {what} called `{name}`"),
            EditError::InLoop { name, line } => write!(
                f,
                "`{name}` is written inside a loop at line {line}: edit the loop, which builds \
                 one feature per iteration"
            ),
            EditError::NoLiteral { name, value } => {
                write!(f, "`{name}` carries no literal `{value}`")
            }
            EditError::Duplicate { name } => {
                write!(
                    f,
                    "`{name}` is already named in this source, so renaming onto it would \
                 make every reference ambiguous"
                )
            }
            EditError::FormulaLocked { expr, line } => write!(
                f,
                "`{expr}` at line {line} is formula-locked: edit the formula or its input \
                 parameters instead"
            ),
            EditError::LoopLocked { expr, loop_line } => write!(
                f,
                "`{expr}` inside loop at line {loop_line} is loop-locked: edit the loop source \
                 instead"
            ),
            EditError::InvalidValue(reason) => write!(f, "invalid replacement value: {reason}"),
        }
    }
}

impl std::error::Error for EditError {}

/// Where a feature statement sits, in bytes, and whether a loop contains it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourcePlacement {
    pub start: usize,
    pub end: usize,
    /// The line of the loop that writes this feature, when one does.
    pub loop_line: Option<usize>,
}

/// Where a feature or placement statement sits, in bytes and 1-based lines, and whether a loop
/// contains it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceStatement {
    pub part: String,
    pub feature: String,
    pub start: usize,
    pub end: usize,
    pub start_line: usize,
    pub end_line: usize,
    /// The line of the loop that writes this feature, when one does.
    pub loop_line: Option<usize>,
}

fn offset(source: &str, at: LineColumn) -> usize {
    let mut line_start = 0usize;
    for (index, line) in source.split_inclusive('\n').enumerate() {
        if index + 1 == at.line {
            let mut chars = line.char_indices();
            for _ in 0..at.column {
                chars.next();
            }
            return line_start + chars.next().map(|(offset, _)| offset).unwrap_or(line.len());
        }
        line_start += line.len();
    }
    source.len()
}

fn span_range(source: &str, span: proc_macro2::Span) -> (usize, usize) {
    (offset(source, span.start()), offset(source, span.end()))
}

struct Finder<'s> {
    source: &'s str,
    wanted: Option<&'s str>,
    part: Option<&'s str>,
    /// Each statement found, in AST visit order.
    found: Vec<SourceStatement>,
    in_loop: Option<usize>,
    in_part: Option<String>,
}

fn is_feature_statement_method(name: &str) -> bool {
    matches!(
        name,
        "feature"
            | "place"
            | "mate"
            | "box_"
            | "box_on"
            | "box_named"
            | "box_on_named"
            | "cylinder"
            | "cylinder_named"
            | "torus"
            | "torus_named"
            | "torus_tube"
            | "coil_spring"
            | "coil_spring_compressed"
            | "coil_spring_full"
            | "slot"
            | "slot_on"
            | "slot_named"
            | "slot_on_named"
            | "revolve"
            | "revolve_named"
            | "revolve_about"
            | "cut_hole"
            | "cut_hole_at"
            | "fillet"
            | "fillet_edges"
            | "fillet_chain"
            | "fillet_chordal"
            | "fillet_variable"
            | "fillet_variable_law"
            | "fillet_variable_edges"
            | "chamfer"
            | "chamfer_chain"
            | "draft"
            | "sweep"
            | "sweep_with"
            | "loft"
            | "loft_named"
            | "datum_plane"
            | "datum_plane_named"
            | "datum_plane_frame"
            | "datum_axis"
            | "datum_axis_named"
            | "datum_axis_on"
            | "shell"
            | "heal"
            | "heal_industrial"
            | "union"
            | "union_fuzzy"
            | "cut"
            | "subtract"
            | "subtract_fuzzy"
            | "intersect"
            | "intersect_fuzzy"
            | "fuse_many"
            | "partition"
            | "partition_with"
            | "concatenate_surfaces"
            | "fill_n_sided"
            | "place_feature"
            | "hide"
            | "dimension"
            | "sketch"
            | "set_constraints"
    )
}

impl<'s, 'ast> Visit<'ast> for Finder<'s> {
    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        let previous = self.in_part.replace(node.sig.ident.to_string());
        visit::visit_item_fn(self, node);
        self.in_part = previous;
    }

    fn visit_expr_for_loop(&mut self, node: &'ast syn::ExprForLoop) {
        let previous = self.in_loop.replace(node.for_token.span.start().line);
        visit::visit_expr_for_loop(self, node);
        self.in_loop = previous;
    }

    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        // A part states one statement per feature; an assembly states one per placement. Both
        // write the name first, so both are found — and edited — by the same means.
        let method_name = node.method.to_string();
        let states = is_feature_statement_method(&method_name);
        if states
            && self
                .part
                .is_none_or(|part| self.in_part.as_deref() == Some(part))
            && let Some(syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(name),
                ..
            })) = node.args.first()
            && self
                .wanted
                .is_none_or(|wanted| base_name(wanted) == name.value())
        {
            let start_pos = node.dot_token.span.start();
            let end_pos = node.paren_token.span.close().end();
            self.found.push(SourceStatement {
                part: self.in_part.clone().unwrap_or_default(),
                feature: name.value(),
                start: offset(self.source, start_pos),
                end: offset(self.source, end_pos),
                start_line: start_pos.line,
                end_line: end_pos.line,
                loop_line: self.in_loop,
            });
        }
        visit::visit_expr_method_call(self, node);
    }
}

fn collect_statements(
    source: &str,
    part: Option<&str>,
    wanted: Option<&str>,
) -> Result<Vec<SourceStatement>, EditError> {
    let file = syn::parse_file(source).map_err(|error| EditError::Unparsable(error.to_string()))?;
    let mut finder = Finder {
        source,
        wanted,
        part,
        found: Vec::new(),
        in_loop: None,
        in_part: None,
    };
    finder.visit_file(&file);
    // A builder chain is nested calls, so the parser meets the last statement first: the order a
    // person reads is the order the statements start in.
    finder.found.sort_by_key(|statement| statement.start);
    Ok(finder.found)
}

/// Find every feature and placement statement in `source`, ordered by starting byte offset.
pub fn locate_statements(source: &str) -> Result<Vec<SourceStatement>, EditError> {
    collect_statements(source, None, None)
}

/// Find the statement that declares `feature` of `part`.
pub fn locate(source: &str, part: &str, feature: &str) -> Result<SourcePlacement, EditError> {
    let found = collect_statements(source, Some(part), Some(feature))?;
    // `lid` names the first statement that writes it, and `lid#2` the second: one definition can
    // be placed more than once, and each placement is its own statement to edit.
    let (wanted, ordinal) = ordinal_of(feature);
    let mut seen = 0usize;
    for statement in &found {
        if statement.feature != wanted {
            continue;
        }
        seen += 1;
        if seen == ordinal {
            return Ok(SourcePlacement {
                start: statement.start,
                end: statement.end,
                loop_line: statement.loop_line,
            });
        }
    }
    Err(EditError::Missing {
        what: "feature",
        name: format!("{part}/{feature}"),
    })
}

/// A name as written, and which of its statements the name means (one, unless it says `#n`).
fn ordinal_of(name: &str) -> (&str, usize) {
    match name.split_once('#') {
        Some((base, ordinal)) => (base, ordinal.parse().unwrap_or(1)),
        None => (name, 1),
    }
}

/// The name without its ordinal.
fn base_name(name: &str) -> &str {
    ordinal_of(name).0
}

/// Replace the first literal `from` written inside `feature` with `to`.
pub fn replace_literal(
    source: &str,
    part: &str,
    feature: &str,
    from: &str,
    to: &str,
) -> Result<String, EditError> {
    let placement = writable(source, part, feature)?;
    let statement = &source[placement.start..placement.end];
    let at = statement.find(from).ok_or_else(|| EditError::NoLiteral {
        name: format!("{part}/{feature}"),
        value: from.to_owned(),
    })?;
    let mut edited = source.to_owned();
    let start = placement.start + at;
    edited.replace_range(start..start + from.len(), to);
    Ok(edited)
}

/// Replace one number in a feature's statement, by its own ordinal.
///
/// A statement can carry the same number twice — a wall 0.6 below and 0.6 above — and a picked
/// face names which of them it is: the ordinal counts the statement's numbers from zero, so
/// "point at the top face" edits the fourth and leaves the third alone.
pub fn replace_literal_at(
    source: &str,
    part: &str,
    feature: &str,
    nth: usize,
    from: &str,
    to: &str,
) -> Result<String, EditError> {
    let placement = writable(source, part, feature)?;
    let statement = &source[placement.start..placement.end];
    let numbers = literal_ranges(statement);
    let at = match numbers.get(nth) {
        Some((start, end)) if &statement[*start..*end] == from => *start,
        // The ordinal names a number that does not read as `from`: the source and the program
        // disagree, which is a refusal rather than a guess.
        _ => {
            return Err(EditError::NoLiteral {
                name: format!("{part}/{feature}"),
                value: from.to_owned(),
            });
        }
    };
    let mut edited = source.to_owned();
    let start = placement.start + at;
    edited.replace_range(start..start + from.len(), to);
    Ok(edited)
}

/// Rename one identity everywhere the source names it: the declaration, the placements that point
/// at it, the fits between it and another part, and the qualified references (`part/feature`).
///
/// A name that is already taken is refused rather than merged: two parts with one identity would
/// make every reference to it ambiguous, which is what the identity is for.
pub fn rename_identity(source: &str, from: &str, to: &str) -> Result<String, EditError> {
    if from == to {
        return Ok(source.to_owned());
    }
    let file = syn::parse_file(source).map_err(|error| EditError::Unparsable(error.to_string()))?;
    let mut literals = Literals {
        source,
        found: Vec::new(),
    };
    literals.visit_file(&file);
    let mut renames: Vec<(usize, usize, String)> = Vec::new();
    let mut declares_from = false;
    let mut declares_to = false;
    for (text, start, end) in &literals.found {
        let value = text.as_str();
        if value == to || value.starts_with(&format!("{to}/")) {
            declares_to = true;
        }
        if value == from {
            declares_from = true;
            renames.push((*start, *end, format!("\"{to}\"")));
            continue;
        }
        if let Some(feature) = value.strip_prefix(&format!("{from}/")) {
            renames.push((*start, *end, format!("\"{to}/{feature}\"")));
        }
    }
    if !declares_from {
        return Err(EditError::Missing {
            what: "identity",
            name: from.to_owned(),
        });
    }
    if declares_to {
        return Err(EditError::Duplicate {
            name: to.to_owned(),
        });
    }
    let mut edited = source.to_owned();
    // Back to front, so an earlier replacement does not move a later range.
    renames.sort_by_key(|(start, _, _)| std::cmp::Reverse(*start));
    for (start, end, text) in renames {
        edited.replace_range(start..end, &text);
    }
    Ok(edited)
}

/// Every string literal of a file, with the text it carries and the byte range it occupies.
struct Literals<'s> {
    source: &'s str,
    found: Vec<(String, usize, usize)>,
}

impl<'s, 'ast> Visit<'ast> for Literals<'s> {
    fn visit_lit_str(&mut self, node: &'ast syn::LitStr) {
        let (start, end) = span_range(self.source, node.span());
        self.found.push((node.value(), start, end));
    }
}

/// The numeric literals in a piece of source, as ranges: a run of digits and points that is not
/// part of a name.
pub fn literal_ranges(source: &str) -> Vec<(usize, usize)> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let digit = bytes[index].is_ascii_digit();
        let joined =
            index > 0 && (bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_');
        if digit && !joined {
            let start = index;
            while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b'.') {
                index += 1;
            }
            found.push((start, index));
        } else {
            index += 1;
        }
    }
    found
}

/// The widest expression that contains a byte range.
struct Outermost<'s> {
    source: &'s str,
    target: (usize, usize),
    widest: Option<(usize, usize)>,
}

impl<'s, 'ast> Visit<'ast> for Outermost<'s> {
    fn visit_expr(&mut self, node: &'ast syn::Expr) {
        let (start, end) = span_range(self.source, node.span());
        if start <= self.target.0 && end >= self.target.1 {
            self.widest = Some(match self.widest {
                Some((wide_start, wide_end)) => (wide_start.min(start), wide_end.max(end)),
                None => (start, end),
            });
        }
        visit::visit_expr(self, node);
    }
}

/// The end of the statement that spans `start..end`.
fn statement_end(source: &str, start: usize, end: usize) -> usize {
    let Ok(file) = syn::parse_file(source) else {
        return end;
    };
    let mut finder = Outermost {
        source,
        target: (start, end),
        widest: None,
    };
    finder.visit_file(&file);
    finder.widest.map(|(_, wide_end)| wide_end).unwrap_or(end)
}

/// The statements a part writes, in the order the source reads them.
pub fn features(source: &str, part: &str) -> Result<Vec<String>, EditError> {
    let found = collect_statements(source, Some(part), None)?;
    Ok(found
        .into_iter()
        .map(|statement| statement.feature)
        .collect())
}

/// Append one statement to the part's chain.
pub fn append_feature(
    source: &str,
    part: &str,
    id: &str,
    command: &str,
) -> Result<String, EditError> {
    let found = collect_statements(source, Some(part), None)?;
    let Some(last) = found.iter().max_by_key(|statement| statement.end) else {
        return Err(EditError::Missing {
            what: "part",
            name: part.to_owned(),
        });
    };
    let line_start = source[..last.start].rfind('\n').map_or(0, |at| at + 1);
    let indent: String = source[line_start..last.start]
        .chars()
        .take_while(|c| c.is_whitespace())
        .collect();
    // A feature goes **before the rules**: rules are values appended to the chain and they describe
    // the body the features built, so a statement added after them would read as if it came after
    // the requirement. The chain ends after the last rule, so the insertion point is the first rule
    // that follows this part's last feature — or the end of the chain when the part has none.
    let chain_end = statement_end(source, last.start, last.end);
    let at = match source[last.end..chain_end].find(".rule(") {
        Some(offset) => {
            let rule_start = last.end + offset;
            // Before the line the rule is on, not before the `.rule(` itself.
            source[..rule_start]
                .rfind('\n')
                .map_or(rule_start, |line| line + 1)
        }
        None => chain_end,
    };
    let mut edited = source.to_owned();
    // One line, one statement: the feature and the call that closes its `Result`, so the chain
    // still ends where the source expects a `Part` and a removal takes the whole statement back.
    // At the end of a chain with no rules the line has to open a new one; before a rule line it is
    // already at the start of a line.
    let opens_a_line = if at == chain_end { "\n" } else { "" };
    edited.insert_str(
        at,
        &format!("{opens_a_line}{indent}.feature(\"{id}\", {command}).expect(\"a distinct id\")\n"),
    );
    Ok(edited)
}

/// Remove the statement that declares `feature`.
pub fn remove_feature(source: &str, part: &str, feature: &str) -> Result<String, EditError> {
    let placement = writable(source, part, feature)?;
    let line_start = source[..placement.start]
        .rfind('\n')
        .unwrap_or(placement.start);
    // A statement the editor wrote closes its `Result` on the same line: the `.expect(...)`
    // belongs to the statement, so a removal takes it with the feature.
    let line_end = source[placement.end..]
        .find('\n')
        .map_or(source.len(), |offset| placement.end + offset);
    let tail = &source[placement.end..line_end];
    let end = if tail.trim_start().starts_with('.') {
        line_end
    } else {
        placement.end
    };
    let mut edited = source.to_owned();
    edited.replace_range(line_start..end, "");
    Ok(edited)
}

fn writable(source: &str, part: &str, feature: &str) -> Result<SourcePlacement, EditError> {
    let placement = locate(source, part, feature)?;
    if let Some(line) = placement.loop_line {
        return Err(EditError::InLoop {
            name: format!("{part}/{feature}"),
            line,
        });
    }
    Ok(placement)
}

#[cfg(test)]
mod tests {
    use crate::{EditError, SourceStatement, literal_ranges, locate, locate_statements};

    #[test]
    fn locate_statements_covers_single_multiline_chained_and_loop_statements() {
        let source = r#"use cadio_design::{Assembly, Part, Placement, mm};

fn helper_command() {}

pub fn cover() -> Part {
    Part::new("cover")
        .feature("wall", body_command(120.0, 160.0, 0.6, 0.6))
        .expect("one distinct id")
        .feature(
            "pocket",
            body_command(
                20.0,
                10.0,
                0.5,
                0.5,
            ),
        )
        .expect("one distinct id")
        .feature("rib_a", body_command(2.0, 4.0, 0.3, 0.3)).expect("id").feature("rib_b", body_command(3.0, 5.0, 0.3, 0.3))
        .expect("one distinct id")
}

pub fn bosses() -> Part {
    let mut part = Part::new("bosses");
    for _i in 0..4 {
        part = part
            .feature(
                "boss",
                body_command(3.0, 3.0, 1.0, 1.0),
            );
    }
    part = part.feature("post", body_command(5.0, 5.0, 1.0, 1.0));
    part
}

pub fn product() -> Result<Assembly, String> {
    Assembly::new("product")
        .place("cover", Placement::origin(), 1)?
        .place("cover", Placement::at(mm(10.0), mm(0.0), mm(0.0)), 1)
}
"#;

        let statements = locate_statements(source).expect("valid source statements");
        let summary: Vec<(&str, &str, usize, usize, Option<usize>)> = statements
            .iter()
            .map(|s| {
                (
                    s.part.as_str(),
                    s.feature.as_str(),
                    s.start_line,
                    s.end_line,
                    s.loop_line,
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                ("cover", "wall", 7, 7, None),
                ("cover", "pocket", 9, 17, None),
                ("cover", "rib_a", 19, 19, None),
                ("cover", "rib_b", 19, 19, None),
                ("bosses", "boss", 27, 30, Some(25)),
                ("bosses", "post", 32, 32, None),
                ("product", "cover", 38, 38, None),
                ("product", "cover", 39, 39, None),
            ]
        );

        for pair in statements.windows(2) {
            assert!(
                pair[0].start < pair[1].start,
                "statements must be sorted by start: {pair:?}"
            );
        }

        for stmt in &statements {
            let text = &source[stmt.start..stmt.end];
            assert!(
                text.starts_with(".feature(") || text.starts_with(".place("),
                "unexpected statement slice: {text:?}"
            );
            assert!(
                text.ends_with(')'),
                "statement slice must end at closing paren: {text:?}"
            );
            assert_eq!(
                text.matches('\n').count(),
                stmt.end_line - stmt.start_line,
                "line span matches newline count in {stmt:?}"
            );
        }

        for &(part, feature) in &[
            ("cover", "wall"),
            ("cover", "pocket"),
            ("cover", "rib_a"),
            ("cover", "rib_b"),
            ("bosses", "boss"),
            ("bosses", "post"),
        ] {
            let placement = locate(source, part, feature).expect("locate matches");
            let stmt: &SourceStatement = statements
                .iter()
                .find(|s| s.part == part && s.feature == feature)
                .expect("statement present");
            assert_eq!(
                (stmt.start, stmt.end, stmt.loop_line),
                (placement.start, placement.end, placement.loop_line)
            );
        }
        let second_place = locate(source, "product", "cover#2").expect("second placement");
        assert_eq!(
            (
                statements[7].start,
                statements[7].end,
                statements[7].loop_line
            ),
            (second_place.start, second_place.end, second_place.loop_line)
        );
    }

    #[test]
    fn locate_statements_handles_utf8_empty_and_unparsable_sources() {
        assert_eq!(locate_statements(""), Ok(Vec::new()));
        assert_eq!(
            locate_statements("fn helper() -> usize { 42 }"),
            Ok(Vec::new())
        );

        let utf8 = "// 180 × 60 plate — αβγ\npub fn p() -> Part {\n    /* π */ Part::new(\"p\").feature(\"wall\", cmd(10.0))\n}\n";
        let statements = locate_statements(utf8).expect("utf8 parses");
        assert_eq!(statements.len(), 1);
        assert_eq!(statements[0].part, "p");
        assert_eq!(statements[0].feature, "wall");
        assert_eq!(statements[0].start_line, 3);
        assert_eq!(statements[0].end_line, 3);
        assert_eq!(statements[0].loop_line, None);
        assert_eq!(
            &utf8[statements[0].start..statements[0].end],
            ".feature(\"wall\", cmd(10.0))"
        );

        let err = locate_statements("pub fn broken( {")
            .expect_err("invalid syntax must return EditError::Unparsable");
        assert!(matches!(err, EditError::Unparsable(_)), "got {err:?}");
    }

    #[test]
    fn literal_ranges_scans_numeric_literals_and_skips_identifier_digits() {
        assert_eq!(literal_ranges(""), Vec::new());
        assert_eq!(literal_ranges("box1 hole_7 v2_0"), Vec::new());

        let single = ".feature(\"wall\", body_command(120.0, 160.0, 0.6, 0.6))";
        let values: Vec<&str> = literal_ranges(single)
            .into_iter()
            .map(|(start, end)| &single[start..end])
            .collect();
        assert_eq!(values, vec!["120.0", "160.0", "0.6", "0.6"]);

        let multi = ".feature(\n    \"hole_2\",\n    place_at(10, -60.0, 20.5, 0.25),\n)";
        let spans = literal_ranges(multi);
        let texts: Vec<&str> = spans
            .iter()
            .map(|&(start, end)| &multi[start..end])
            .collect();
        assert_eq!(texts, vec!["10", "60.0", "20.5", "0.25"]);
        assert_eq!(spans[0], (37, 39));
        assert_eq!(spans[1], (42, 46));
    }
}
