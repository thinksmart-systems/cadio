//! Why an operation did not produce a body.
//!
//! Every variant is a statement about the caller's request or about our own
//! limit. None of them mean "here is an approximation instead".

use std::borrow::Cow;

use crate::capability::Capability;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KernelError {
    /// The request is outside the capability closure.
    Unsupported {
        capability: Capability,
        /// The kernel's own words. A literal for a fixed limit; an owned sentence when the
        /// refusal names what the caller's geometry did, such as the edge that does not close.
        reason: Cow<'static, str>,
    },
    /// The input describes no region, so there is nothing to build.
    Degenerate { what: &'static str },
    /// A topological decision fell inside the predicate margin.
    Ambiguous { predicate: &'static str },
    /// The result failed a structural check; the operation is a defect.
    InvalidTopology { check: &'static str },
}

impl KernelError {
    pub fn unsupported(capability: Capability, reason: impl Into<Cow<'static, str>>) -> Self {
        Self::Unsupported {
            capability,
            reason: reason.into(),
        }
    }
}

impl std::fmt::Display for KernelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KernelError::Unsupported { capability, reason } => write!(
                f,
                "unsupported capability `{}`: {reason}",
                capability.label()
            ),
            KernelError::Degenerate { what } => write!(f, "degenerate input: {what}"),
            KernelError::Ambiguous { predicate } => {
                write!(f, "predicate `{predicate}` is inside its margin")
            }
            KernelError::InvalidTopology { check } => {
                write!(f, "result failed the `{check}` check")
            }
        }
    }
}

impl std::error::Error for KernelError {}
