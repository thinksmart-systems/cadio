//! Comparing our result against a recorded reference observation.
//!
//! The observation format is the exact-tracer convention: a frozen record, bound
//! to the producer that made it and to an absolute and relative tolerance,
//! asserted by an ordinary test. See `fixtures/kernel/observations/README.md`.

use serde::Deserialize;
use serde_json::Value;

use cadio_model::Body;

use crate::mass;

/// One recorded reference result.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Observation {
    pub schema: String,
    pub capability: String,
    /// The input that produced the record, in the operation's own vocabulary.
    pub input: Value,
    /// How the analytic observation differs in kind from a closed solid, when it does. `wire-sheet`
    /// denotes an open boundary-extruded sheet, so its structure and
    /// volume are not comparable with a solid; its lateral area still is, against the
    /// perimeter the profile states.
    #[serde(default)]
    pub reference_kind: Option<String>,
    pub reference: Reference,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Reference {
    pub source: Source,
    pub structure: Structure,
    pub numbers: Numbers,
    pub tolerance: Tolerance,
}

/// Who produced the record. Without all three fields the observation is not
/// evidence, so the harness refuses it rather than comparing a placeholder.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Source {
    pub family: String,
    pub version: String,
    pub operation: String,
    pub recorded: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub struct Structure {
    pub shells: usize,
    pub faces: usize,
    pub edges: usize,
    pub vertices: usize,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub struct Numbers {
    pub volume: f64,
    pub area: f64,
}

/// An absolute and a relative part, because a comparison that holds at one scale
/// does not automatically hold at another.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Tolerance {
    pub absolute: f64,
    pub relative: f64,
    pub unit: String,
}

impl Tolerance {
    fn accepts(&self, expected: f64, actual: f64) -> bool {
        let allowed = self.absolute + self.relative * expected.abs().max(actual.abs());
        (expected - actual).abs() <= allowed
    }
}

/// A field that disagreed with the record.
#[derive(Clone, Debug, PartialEq)]
pub struct Mismatch {
    pub field: &'static str,
    pub expected: String,
    pub actual: String,
}

impl std::fmt::Display for Mismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: expected {}, got {}",
            self.field, self.expected, self.actual
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObservationError {
    /// The record does not say who produced it, so it proves nothing.
    MissingProvenance,
    /// The record was written against a schema this build does not read.
    UnknownSchema { declared: String },
}

impl std::fmt::Display for ObservationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ObservationError::MissingProvenance => write!(
                f,
                "the observation does not name its producing family, version and operation"
            ),
            ObservationError::UnknownSchema { declared } => {
                write!(f, "observation schema {declared} is not readable")
            }
        }
    }
}

/// The schema string this build reads.
pub const SCHEMA: &str = "cadio.kernel.observation/1";

impl Observation {
    /// Read one record, refusing anything that could not be evidence.
    pub fn parse(text: &str) -> Result<Self, ObservationError> {
        let observation: Self =
            serde_json::from_str(text).map_err(|_| ObservationError::MissingProvenance)?;
        observation.check()?;
        Ok(observation)
    }

    fn check(&self) -> Result<(), ObservationError> {
        if self.schema != SCHEMA {
            return Err(ObservationError::UnknownSchema {
                declared: self.schema.clone(),
            });
        }
        if self.reference.source.family.is_empty()
            || self.reference.source.version.is_empty()
            || self.reference.source.operation.is_empty()
        {
            return Err(ObservationError::MissingProvenance);
        }
        Ok(())
    }

    /// Compare a body against this record, returning every field that disagreed.
    pub fn compare(&self, body: &Body) -> Vec<Mismatch> {
        let mut mismatches = Vec::new();
        let expected = &self.reference.structure;
        let actual = Structure {
            shells: body.shells.len(),
            faces: body.face_count(),
            edges: body.edges.len(),
            vertices: body.vertices.len(),
        };
        for (field, expected, actual) in [
            ("structure.shells", expected.shells, actual.shells),
            ("structure.faces", expected.faces, actual.faces),
            ("structure.edges", expected.edges, actual.edges),
            ("structure.vertices", expected.vertices, actual.vertices),
        ] {
            if expected != actual {
                mismatches.push(Mismatch {
                    field,
                    expected: expected.to_string(),
                    actual: actual.to_string(),
                });
            }
        }

        let tolerance = &self.reference.tolerance;
        for (field, expected, actual) in [
            (
                "numbers.volume",
                self.reference.numbers.volume,
                mass::try_volume(body),
            ),
            (
                "numbers.area",
                self.reference.numbers.area,
                mass::try_area(body),
            ),
        ] {
            if !actual
                .as_ref()
                .is_ok_and(|&value| tolerance.accepts(expected, value))
            {
                mismatches.push(Mismatch {
                    field,
                    expected: format!("{expected}"),
                    actual: match actual {
                        Ok(value) => value.to_string(),
                        Err(error) => error.to_string(),
                    },
                });
            }
        }
        mismatches
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::Limit;
    use crate::extrude;

    fn box_body() -> Body {
        extrude(
            &cadio_model::Profile::rectangle(2.0, 3.0),
            Limit::offset(4.0),
            Limit::offset(4.0),
            cadio_model::Tolerance::default(),
        )
        .expect("extrudes")
    }

    fn record(volume: f64) -> String {
        format!(
            r#"{{"schema":"{SCHEMA}","capability":"extrude-rectangle","input":{{}},
                "reference":{{"source":{{"family":"f","version":"1","operation":"op","recorded":"2026-10-28"}},
                "structure":{{"shells":1,"faces":6,"edges":12,"vertices":8}},
                "numbers":{{"volume":{volume},"area":92.0}},
                "tolerance":{{"absolute":1e-9,"relative":1e-12,"unit":"model"}}}}}}"#
        )
    }

    #[test]
    fn a_matching_record_reports_no_mismatch() {
        let observation = Observation::parse(&record(48.0)).expect("parses");
        assert_eq!(observation.compare(&box_body()), Vec::new());
    }

    #[test]
    fn a_wrong_number_names_the_field() {
        let observation = Observation::parse(&record(49.0)).expect("parses");
        let mismatches = observation.compare(&box_body());
        assert_eq!(mismatches.len(), 1);
        assert_eq!(mismatches[0].field, "numbers.volume");
        assert!(mismatches[0].to_string().contains("expected 49"));
    }

    #[test]
    fn a_record_without_provenance_is_not_evidence() {
        let text = format!(
            r#"{{"schema":"{SCHEMA}","capability":"extrude-rectangle","input":{{}},
                "reference":{{"source":{{"family":"","version":"","operation":"","recorded":""}},
                "structure":{{"shells":1,"faces":6,"edges":12,"vertices":8}},
                "numbers":{{"volume":48.0,"area":92.0}},
                "tolerance":{{"absolute":1e-9,"relative":1e-12,"unit":"model"}}}}}}"#
        );
        assert_eq!(
            Observation::parse(&text),
            Err(ObservationError::MissingProvenance)
        );
    }

    #[test]
    fn a_record_from_another_schema_is_refused() {
        let text = record(48.0).replace(SCHEMA, "cadio.kernel.observation/2");
        assert_eq!(
            Observation::parse(&text),
            Err(ObservationError::UnknownSchema {
                declared: "cadio.kernel.observation/2".to_owned()
            })
        );
    }
}
