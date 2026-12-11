//! What the channel has carried, kept short enough to read.

use std::collections::VecDeque;

/// One call: what it was, how it went, and what it moved.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Entry {
    /// 1-based monotonic call sequence within this launch.
    pub sequence: u64,
    /// The command id.
    pub command: String,
    /// The entity the call was about, when its parameters name one: the id a person sees in the tree,
    /// so "doc.cut_hole" becomes "doc.cut_hole · f1" in the status bar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The entity the call created (from `response.result["id"]` or `response.result["created"][0]`),
    /// when its parameters did not already name a target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    /// A short digest of the parameters, so a person recognises the call without reading a JSON blob.
    pub digest: String,
    /// Whether the command ran and returned a result.
    pub ok: bool,
    /// Whether the document revision advanced (`revision_after > revision_before`).
    pub mutated: bool,
    /// The refusal's kind, when it refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The exact refusal reason, when it refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// How long the call took, measured once.
    pub elapsed_ms: f64,
    pub revision_before: u64,
    pub revision_after: u64,
}

impl Entry {
    /// Target entity ID for UI locate actions: explicit parameter target, else created entity ID.
    pub fn locate_target(&self) -> Option<&str> {
        self.target.as_deref().or(self.created.as_deref())
    }
}

/// The last `capacity` calls, newest first when read.
pub struct Journal {
    entries: VecDeque<Entry>,
    capacity: usize,
}

impl Default for Journal {
    fn default() -> Self {
        Self::new(50)
    }
}

impl Journal {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(capacity.max(1)),
            capacity: capacity.max(1),
        }
    }

    pub fn record(&mut self, entry: Entry) {
        if self.entries.len() == self.capacity {
            self.entries.pop_back();
        }
        self.entries.push_front(entry);
    }

    /// Newest first.
    pub fn entries(&self) -> &VecDeque<Entry> {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Which entity a call names, if it names one: the first of `id`, `on` or `target` that is a string.
pub fn target_of(params: &serde_json::Value) -> Option<String> {
    ["id", "on", "target", "a"]
        .iter()
        .find_map(|key| params.get(key).and_then(serde_json::Value::as_str))
        .map(str::to_owned)
}

/// Which entity a call created or reported in its result (`id`, `created[0]`, or string `created`).
pub fn created_of(result: Option<&serde_json::Value>) -> Option<String> {
    let result = result?;
    result
        .get("id")
        .and_then(serde_json::Value::as_str)
        .or_else(|| {
            result
                .get("created")
                .and_then(serde_json::Value::as_array)
                .and_then(|items| items.first())
                .and_then(serde_json::Value::as_str)
        })
        .or_else(|| result.get("created").and_then(serde_json::Value::as_str))
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// A short, stable digest of a parameter object: enough to recognise a call, not a hash to rely on.
pub fn digest(params: &serde_json::Value) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    params.to_string().hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}
