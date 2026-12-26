//! Deterministic pure-Rust tokenizer for `cadio-design` L1/L2/L3 DSL source.
//!
//! Produces contiguous, UTF-8 safe byte spans covering `0..source.len()` in ascending order,
//! classifying syntax elements for editor highlighting without altering [`crate::AstBindingMap`]
//! or Strict AST Ownership write-back spans.

use std::ops::Range;

/// Semantic syntax-highlight category for a Rust DSL token.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DslTokenKind {
    /// Rust language keyword (`fn`, `pub`, `let`, `mut`, `use`, `for`, `in`, `if`, `else`, `true`, `false`, ...).
    Keyword,
    /// Cadio domain type/builder (`Part`, `Plate`, `Cylinder`, `Circle`, `Sketch`, `Assembly`, `Occurrence`, `Mate`, `Plane`, `Material`, `Interval`, `Command`, ...) or Rust type.
    TypeOrBuilder,
    /// Numeric literal (`12.5`, `1_000.0`, `42usize`, `1e-3`, `0xff`, ...).
    Number,
    /// String, raw string, byte string, or character literal.
    String,
    /// Line (`//`, `///`, `//!`) or block (`/* ... */`, including nested) comment.
    Comment,
    /// Operator or punctuation token (`::`, `->`, `..=`, `+`, `(`, `)`, `;`, ...).
    Operator,
    /// Non-keyword, non-type identifier (`mm`, `box_`, `base_w`, `PI`, ...).
    Identifier,
    /// Contiguous whitespace (` `, `\t`, `\n`, `\r`, ...).
    Whitespace,
}

/// A contiguous byte-span token in a `cadio-design` Rust DSL source string.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DslToken {
    /// Highlight category assigned to this span.
    pub kind: DslTokenKind,
    /// Inclusive UTF-8 byte start offset in the scanned source.
    pub start: usize,
    /// Exclusive UTF-8 byte end offset in the scanned source.
    pub end: usize,
}

impl DslToken {
    /// Byte length of this token.
    pub const fn len(&self) -> usize {
        self.end - self.start
    }

    /// Returns `true` when the byte span is empty.
    pub const fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Byte range `start..end` in the source string.
    pub const fn range(&self) -> Range<usize> {
        self.start..self.end
    }

    /// Source slice covered by this token.
    pub fn slice<'a>(&self, source: &'a str) -> &'a str {
        &source[self.start..self.end]
    }
}

/// Tokenize a `cadio-design` L1/L2/L3 Rust DSL source buffer into contiguous, ordered [`DslToken`]s.
///
/// The emitted tokens deterministically partition `0..source.len()` with zero gaps or overlaps,
/// even on partially edited or syntactically incomplete buffers.
pub fn tokenize_rust_dsl(source: &str) -> Vec<DslToken> {
    let mut tokens = Vec::new();
    let mut pos = 0usize;

    while pos < source.len() {
        let rest = &source[pos..];
        let Some(ch) = rest.chars().next() else {
            break;
        };

        if ch.is_whitespace() {
            let end = scan_whitespace(source, pos);
            tokens.push(DslToken {
                kind: DslTokenKind::Whitespace,
                start: pos,
                end,
            });
            pos = end;
            continue;
        }

        if rest.starts_with("//") {
            let end = scan_line_comment(source, pos);
            tokens.push(DslToken {
                kind: DslTokenKind::Comment,
                start: pos,
                end,
            });
            pos = end;
            continue;
        }

        if rest.starts_with("/*") {
            let end = scan_block_comment(source, pos);
            tokens.push(DslToken {
                kind: DslTokenKind::Comment,
                start: pos,
                end,
            });
            pos = end;
            continue;
        }

        if let Some(end) = scan_raw_string(source, pos) {
            tokens.push(DslToken {
                kind: DslTokenKind::String,
                start: pos,
                end,
            });
            pos = end;
            continue;
        }

        if rest.starts_with("b\"") || rest.starts_with("c\"") {
            let end = scan_quoted_string(source, pos + 2);
            tokens.push(DslToken {
                kind: DslTokenKind::String,
                start: pos,
                end,
            });
            pos = end;
            continue;
        }

        if ch == '"' {
            let end = scan_quoted_string(source, pos + 1);
            tokens.push(DslToken {
                kind: DslTokenKind::String,
                start: pos,
                end,
            });
            pos = end;
            continue;
        }

        if rest.starts_with("b'")
            && let Some(len) = scan_char_literal(&rest[1..])
        {
            let end = pos + 1 + len;
            tokens.push(DslToken {
                kind: DslTokenKind::String,
                start: pos,
                end,
            });
            pos = end;
            continue;
        }

        if ch == '\'' {
            if let Some(len) = scan_char_literal(rest) {
                let end = pos + len;
                tokens.push(DslToken {
                    kind: DslTokenKind::String,
                    start: pos,
                    end,
                });
                pos = end;
            } else {
                let end = pos + 1;
                tokens.push(DslToken {
                    kind: DslTokenKind::Operator,
                    start: pos,
                    end,
                });
                pos = end;
            }
            continue;
        }

        if rest.starts_with("r#")
            && let Some(next) = rest[2..].chars().next()
            && is_ident_start(next)
        {
            let end = scan_ident_continue(source, pos + 2 + next.len_utf8());
            tokens.push(DslToken {
                kind: DslTokenKind::Identifier,
                start: pos,
                end,
            });
            pos = end;
            continue;
        }

        if ch.is_ascii_digit() {
            let end = scan_number(source, pos);
            tokens.push(DslToken {
                kind: DslTokenKind::Number,
                start: pos,
                end,
            });
            pos = end;
            continue;
        }

        if is_ident_start(ch) {
            let end = scan_ident_continue(source, pos + ch.len_utf8());
            let word = &source[pos..end];
            let kind = classify_identifier(word);
            tokens.push(DslToken {
                kind,
                start: pos,
                end,
            });
            pos = end;
            continue;
        }

        let end = scan_operator(source, pos, ch);
        tokens.push(DslToken {
            kind: DslTokenKind::Operator,
            start: pos,
            end,
        });
        pos = end;
    }

    tokens
}

fn scan_whitespace(source: &str, mut pos: usize) -> usize {
    while let Some(ch) = source[pos..].chars().next() {
        if !ch.is_whitespace() {
            break;
        }
        pos += ch.len_utf8();
    }
    pos
}

fn scan_line_comment(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let mut pos = start + 2;
    while pos < bytes.len() {
        if bytes[pos] == b'\n' || (bytes[pos] == b'\r' && bytes.get(pos + 1) == Some(&b'\n')) {
            break;
        }
        let Some(ch) = source[pos..].chars().next() else {
            break;
        };
        pos += ch.len_utf8();
    }
    pos
}

fn scan_block_comment(source: &str, start: usize) -> usize {
    let mut pos = start + 2;
    let mut depth = 1usize;
    while pos < source.len() && depth > 0 {
        let rest = &source[pos..];
        if rest.starts_with("/*") {
            depth += 1;
            pos += 2;
        } else if rest.starts_with("*/") {
            depth -= 1;
            pos += 2;
        } else {
            let Some(ch) = rest.chars().next() else {
                break;
            };
            pos += ch.len_utf8();
        }
    }
    pos
}

fn scan_raw_string(source: &str, start: usize) -> Option<usize> {
    let rest = &source[start..];
    let prefix_len = if rest.starts_with("br") || rest.starts_with("cr") {
        2
    } else if rest.starts_with('r') {
        1
    } else {
        return None;
    };

    let bytes = source.as_bytes();
    let mut cursor = start + prefix_len;
    while bytes.get(cursor) == Some(&b'#') {
        cursor += 1;
    }
    if bytes.get(cursor) != Some(&b'"') {
        return None;
    }
    let hashes = cursor - (start + prefix_len);
    cursor += 1;

    while cursor < source.len() {
        let Some(ch) = source[cursor..].chars().next() else {
            break;
        };
        cursor += ch.len_utf8();
        if ch == '"'
            && bytes
                .get(cursor..cursor + hashes)
                .is_some_and(|slice| slice.iter().all(|&b| b == b'#'))
        {
            return Some(cursor + hashes);
        }
    }

    Some(source.len())
}

fn scan_quoted_string(source: &str, mut pos: usize) -> usize {
    while pos < source.len() {
        let Some(ch) = source[pos..].chars().next() else {
            break;
        };
        pos += ch.len_utf8();
        if ch == '\\' {
            if let Some(escaped) = source[pos..].chars().next() {
                pos += escaped.len_utf8();
            }
        } else if ch == '"' {
            break;
        }
    }
    pos
}

fn scan_char_literal(rest: &str) -> Option<usize> {
    let mut chars = rest.char_indices();
    let (_, quote) = chars.next()?;
    if quote != '\'' {
        return None;
    }
    let (_, first) = chars.next()?;
    if first == '\'' || first == '\n' || first == '\r' {
        return None;
    }
    if first == '\\' {
        let (_, esc) = chars.next()?;
        if esc == '\n' || esc == '\r' {
            return None;
        }
        if esc == 'x' {
            let (_, d1) = chars.next()?;
            let (_, d2) = chars.next()?;
            if !d1.is_ascii_hexdigit() || !d2.is_ascii_hexdigit() {
                return None;
            }
            let (end_idx, close) = chars.next()?;
            return (close == '\'').then_some(end_idx + 1);
        }
        if esc == 'u' {
            let (_, open) = chars.next()?;
            if open != '{' {
                return None;
            }
            let mut count = 0usize;
            for (_, c) in chars.by_ref() {
                if c == '}' {
                    if count == 0 {
                        return None;
                    }
                    let (end_idx, close) = chars.next()?;
                    return (close == '\'').then_some(end_idx + 1);
                }
                if c.is_ascii_hexdigit() || c == '_' {
                    count += 1;
                    if count > 12 {
                        return None;
                    }
                } else {
                    return None;
                }
            }
            return None;
        }
        let (end_idx, close) = chars.next()?;
        return (close == '\'').then_some(end_idx + 1);
    }

    let (end_idx, close) = chars.next()?;
    (close == '\'').then_some(end_idx + 1)
}

fn scan_number(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let mut pos = start;

    let mut is_prefixed = false;
    if bytes[pos] == b'0'
        && let Some(&prefix) = bytes.get(pos + 1)
    {
        match prefix {
            b'x' | b'X' => {
                is_prefixed = true;
                pos += 2;
                while bytes
                    .get(pos)
                    .is_some_and(|b| b.is_ascii_hexdigit() || *b == b'_')
                {
                    pos += 1;
                }
            }
            b'b' | b'B' => {
                is_prefixed = true;
                pos += 2;
                while bytes
                    .get(pos)
                    .is_some_and(|&b| b == b'0' || b == b'1' || b == b'_')
                {
                    pos += 1;
                }
            }
            b'o' | b'O' => {
                is_prefixed = true;
                pos += 2;
                while bytes
                    .get(pos)
                    .is_some_and(|&b| (b'0'..=b'7').contains(&b) || b == b'_')
                {
                    pos += 1;
                }
            }
            _ => {}
        }
    }

    if !is_prefixed {
        while bytes
            .get(pos)
            .is_some_and(|b| b.is_ascii_digit() || *b == b'_')
        {
            pos += 1;
        }

        if bytes.get(pos) == Some(&b'.') {
            let after_dot = source[pos + 1..].chars().next();
            if after_dot.is_some_and(|c| c.is_ascii_digit()) {
                pos += 1;
                while bytes
                    .get(pos)
                    .is_some_and(|b| b.is_ascii_digit() || *b == b'_')
                {
                    pos += 1;
                }
            } else if after_dot.is_none_or(|c| c != '.' && !is_ident_start(c)) {
                pos += 1;
            }
        }

        if matches!(bytes.get(pos), Some(b'e' | b'E')) {
            let mut exp_pos = pos + 1;
            if matches!(bytes.get(exp_pos), Some(b'+' | b'-')) {
                exp_pos += 1;
            }
            if bytes.get(exp_pos).is_some_and(u8::is_ascii_digit) {
                pos = exp_pos;
                while bytes
                    .get(pos)
                    .is_some_and(|b| b.is_ascii_digit() || *b == b'_')
                {
                    pos += 1;
                }
            }
        }
    }

    scan_ident_continue(source, pos)
}

fn scan_ident_continue(source: &str, mut pos: usize) -> usize {
    while let Some(ch) = source[pos..].chars().next() {
        if !is_ident_continue(ch) {
            break;
        }
        pos += ch.len_utf8();
    }
    pos
}

fn scan_operator(source: &str, pos: usize, first: char) -> usize {
    const MULTI_OPS: &[&str] = &[
        "..=", "<<=", ">>=", "::", "->", "=>", "..", "==", "!=", "<=", ">=", "&&", "||", "<<",
        ">>", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=",
    ];
    let rest = &source[pos..];
    for op in MULTI_OPS {
        if rest.starts_with(op) {
            return pos + op.len();
        }
    }
    pos + first.len_utf8()
}

fn is_ident_start(ch: char) -> bool {
    ch == '_' || ch.is_alphabetic()
}

fn is_ident_continue(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

fn classify_identifier(word: &str) -> DslTokenKind {
    if is_keyword(word) {
        DslTokenKind::Keyword
    } else if is_type_or_builder(word) {
        DslTokenKind::TypeOrBuilder
    } else {
        DslTokenKind::Identifier
    }
}

fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "abstract"
            | "as"
            | "async"
            | "await"
            | "become"
            | "box"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "do"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "final"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "macro"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "override"
            | "priv"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "try"
            | "type"
            | "typeof"
            | "unsafe"
            | "unsized"
            | "use"
            | "virtual"
            | "where"
            | "while"
            | "yield"
    )
}

fn is_type_or_builder(word: &str) -> bool {
    if matches!(
        word,
        "Part"
            | "Plate"
            | "Cylinder"
            | "Circle"
            | "Sketch"
            | "ExtrudedSketch"
            | "ConstraintBuilder"
            | "SketchConstraint"
            | "ConstraintKind"
            | "ArcTarget"
            | "Assembly"
            | "Occurrence"
            | "Leaf"
            | "Fit"
            | "Mate"
            | "MateKind"
            | "MateDofKind"
            | "MateError"
            | "SolvedMateTree"
            | "AssemblyMate"
            | "TopologyAnchor"
            | "Plane"
            | "Placement"
            | "Material"
            | "Interval"
            | "Unit"
            | "Length"
            | "Millimetre"
            | "Centimetre"
            | "Metre"
            | "Inch"
            | "Profile"
            | "OpenProfile"
            | "Open"
            | "Closed"
            | "Rule"
            | "Context"
            | "Refusal"
            | "Status"
            | "Exit"
            | "Report"
            | "Outcome"
            | "Finding"
            | "Duplicate"
            | "Feature"
            | "FeatureId"
            | "FeatureError"
            | "Confirmation"
            | "Manifest"
            | "ManifestError"
            | "ExportFormat"
            | "Exports"
            | "FailOn"
            | "Checked"
            | "ExportError"
            | "Build"
            | "Cache"
            | "Command"
            | "DatumPlaneParams"
            | "DatumAxisParams"
            | "ChamferParams"
            | "FilletParams"
            | "FilletVariableParams"
            | "FilletFaceToFaceParams"
            | "FilletVertexSetbackParams"
            | "VertexEdgeSetbackParam"
            | "DraftParams"
            | "SweepParams"
            | "SweepCurve"
            | "SweepPath"
            | "SweepOptions"
            | "SweepLaw"
            | "SweepSourceRecipe"
            | "LoftParams"
            | "LoftSection"
            | "LoftSectionSpec"
            | "OffsetFacesParams"
            | "MoveFacesParams"
            | "ReplaceFaceParams"
            | "ReplaceSurface"
            | "DeleteFacesParams"
            | "DefeatureParams"
            | "DefeatureMode"
            | "HealParams"
            | "Sense"
            | "BooleanParams"
            | "CreateBodyParams"
            | "CreateProfileParams"
            | "DimensionParams"
            | "ShellParams"
            | "MirrorParams"
            | "PlaneRef"
            | "DirectionRef"
            | "ExplicitPlane"
            | "IntoDefeatureMode"
            | "IntoDirectionRef"
            | "IntoPlaneRef"
            | "IntoSweepPath"
            | "Body"
            | "Document"
            | "DocumentId"
            | "Record"
            | "SourceLocation"
            | "Result"
            | "Option"
            | "Some"
            | "None"
            | "Ok"
            | "Err"
            | "String"
            | "Vec"
            | "Box"
            | "BTreeMap"
            | "BTreeSet"
            | "Default"
            | "f64"
            | "f32"
            | "usize"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "bool"
            | "str"
            | "char"
    ) {
        return true;
    }

    // PascalCase identifiers (starts with ASCII uppercase and has at least one ASCII lowercase)
    // represent Cadio L3 command parameter structs, enum variants, and domain builders while
    // leaving SCREAMING_SNAKE_CASE constants (`PI`, `CREATE_BODY`) as `Identifier`.
    let mut bytes = word.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_uppercase() && bytes.any(|b| b.is_ascii_lowercase())
}
