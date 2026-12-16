//! A part's features, their identities, and the check that makes them exportable.
//!
//! A feature's identity is the id written in the source, qualified by its part, so an
//! insertion leaves every other identity in place. The id is required: `feature` takes it,
//! and a duplicate within one part is refused rather than renamed.

use cadio_model::SourceLocation;

/// Two features of one part that carry the same id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Duplicate {
    pub part: String,
    pub feature: String,
    /// Where the first statement carrying the id is, when the source recorded it.
    pub first: Option<SourceLocation>,
    /// Where the repeating statement is, when the source recorded it.
    pub second: Option<SourceLocation>,
    /// Why the id was refused: a duplicate, or a name the separator makes ambiguous.
    pub reason: String,
}

impl std::fmt::Display for Duplicate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "`{}/{}`: {}", self.part, self.feature, self.reason)?;
        match (&self.first, &self.second) {
            (Some(first), Some(second)) => write!(f, " (first at {first}, again at {second})"),
            (None, Some(second)) => write!(f, " (at {second})"),
            _ => Ok(()),
        }
    }
}

impl std::error::Error for Duplicate {}

/// Why a feature statement was refused.
#[derive(Clone, Debug, PartialEq)]
pub enum FeatureError {
    /// The id is already declared on this part, or is not a usable id.
    Duplicate(Box<Duplicate>),
    /// The command's parameters are outside what the model accepts.
    Invalid(String),
}

impl std::fmt::Display for FeatureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FeatureError::Duplicate(why) => why.fmt(f),
            FeatureError::Invalid(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for FeatureError {}

impl From<Box<Duplicate>> for FeatureError {
    fn from(why: Box<Duplicate>) -> Self {
        FeatureError::Duplicate(why)
    }
}

/// The identity of one feature: its part, and the id written on its statement.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FeatureId {
    part: String,
    feature: String,
}

impl FeatureId {
    /// An identity from a part name and an id.
    ///
    /// The separator is `/`, so neither half may carry one; an empty half is refused for the
    /// same reason a missing id is.
    pub fn new(part: impl Into<String>, feature: impl Into<String>) -> Result<Self, String> {
        let (part, feature) = (part.into(), feature.into());
        for (what, value) in [("part", &part), ("feature", &feature)] {
            if value.is_empty() {
                return Err(format!("a {what} name is required"));
            }
            if !cadio_model::document::is_valid_feature_component(value) {
                return Err(format!(
                    "invalid {what} name `{value}`: expected one document path component"
                ));
            }
        }
        Ok(Self { part, feature })
    }

    /// The part the feature belongs to.
    pub fn part(&self) -> &str {
        &self.part
    }

    /// The id written in the source.
    pub fn feature(&self) -> &str {
        &self.feature
    }

    /// The identity as it is quoted: `back_cover/shell`.
    pub fn qualified(&self) -> String {
        format!("{}/{}", self.part, self.feature)
    }
}

/// What a finding says happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    /// The rule holds.
    Ok,
    /// The rule does not hold.
    Failed,
    /// The rule's quantity could not be measured, with the reason on the finding.
    Refused,
}

impl Outcome {
    pub fn words(self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::Failed => "FAIL",
            Outcome::Refused => "refused",
        }
    }
}

/// One answered requirement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// `rule`, `fit`, `clear` or `refuse`.
    pub kind: String,
    /// What was asked: `min_wall(1.20)`.
    pub subject: String,
    /// Which entity it is about, as `part/feature`.
    pub entity: String,
    /// The measured value, or the reason when the rule was refused.
    pub value: String,
    pub outcome: Outcome,
}

impl Finding {
    pub fn new(
        kind: impl Into<String>,
        subject: impl Into<String>,
        entity: impl Into<String>,
        value: impl Into<String>,
        outcome: Outcome,
    ) -> Self {
        Self {
            kind: kind.into(),
            subject: subject.into(),
            entity: entity.into(),
            value: value.into(),
            outcome,
        }
    }

    /// The line the check prints.
    pub fn line(&self) -> String {
        format!(
            "{:<6} {:<22} {:<20} {:>8}  {}",
            self.kind,
            self.subject,
            self.entity,
            self.value,
            self.outcome.words()
        )
    }
}
