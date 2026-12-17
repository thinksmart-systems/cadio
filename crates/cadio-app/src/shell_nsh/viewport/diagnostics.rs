//! Map a model check's result to the bodies shown by both native presenters.
use super::*;
use std::collections::BTreeSet;

pub(super) struct Diagnostics {
    clashes: BTreeSet<String>,
    warnings: BTreeSet<String>,
}

impl Diagnostics {
    pub(super) fn read<'a>(w: &Workbench, ids: impl Iterator<Item = Cow<'a, str>>) -> Self {
        let mut clashes: BTreeSet<_> = w.session().interfering_entities().into_iter().collect();
        clashes.extend(w.sweep_clashes().iter().cloned());
        let mut warnings = BTreeSet::new();
        if let Some(card) = w.refusal_card() {
            warnings.extend(card.targets.iter().cloned());
        }
        if !w.findings_dismissed()
            && let Some(project) = w.session().design()
        {
            let drawn: Vec<_> = ids.collect();
            for finding in project.findings.iter().filter(|f| f.outcome != "ok") {
                let set = if finding.subject == "interference" {
                    &mut clashes
                } else {
                    &mut warnings
                };
                for id in &drawn {
                    if check_names_entity(&finding.entity, id) {
                        set.insert(id.as_ref().to_owned());
                    }
                }
            }
        }
        Self { clashes, warnings }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.clashes.is_empty() && self.warnings.is_empty()
    }

    pub(super) fn tint(&self, id: &str, t: &crate::theme::Tokens) -> Option<(nsh_core::Rgba, f32)> {
        if self.clashes.contains(id) {
            Some((color!(t, axis_x), 0.45))
        } else if self.warnings.contains(id) {
            Some((color!(t, warning), 0.42))
        } else {
            None
        }
    }
}

fn check_names_entity(query: &str, id: &str) -> bool {
    let pair = query.contains(" ↔ ");
    query.split(" ↔ ").any(|part| {
        let part = part.split('#').next().unwrap_or("").trim();
        if part.is_empty() {
            return false;
        }
        let prefix =
            |key: &str| id == key || id.strip_prefix(key).is_some_and(|s| s.starts_with('/'));
        let leaf = part.rsplit('/').next().unwrap_or(part);
        prefix(part) || (pair && (prefix(leaf) || id.rsplit('/').next() == Some(leaf)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clashes_colour_both_bodies_in_both_presenters_until_separated_or_dismissed() {
        let mut w = Workbench::new();
        for _ in 0..2 {
            w.call(
                "doc.create_body",
                json!({"width":20.,"height":20.,"below":10.,"above":10.}),
            )
            .unwrap();
        }
        w.call("doc.place", json!({"id":"f2","x":8.})).unwrap();
        let size = [600., 400.];
        let before = Snapshot::new(&w, size, None);
        w.call("observe.clash", json!({})).unwrap();
        let clash = Snapshot::new(&w, size, Some(&before));
        assert!(Arc::ptr_eq(&before.geometry, &clash.geometry));
        assert_ne!(before.paint_revision, clash.paint_revision);
        let red = |s: &Snapshot| {
            s.highlights
                .iter()
                .filter(|h| {
                    h.kind == gpu::HighlightKind::Entity
                        && h.rgba[0] > h.rgba[2]
                        && h.rgba[0] > h.rgba[1]
                })
                .count()
        };
        assert_eq!(red(&clash), 2);
        w.call("ui.escape", json!({})).unwrap();
        let clear = Snapshot::new(&w, size, Some(&clash));
        assert_eq!(red(&clear), 0);
        w.call("observe.clash", json!({})).unwrap();
        w.call("doc.place", json!({"id":"f2","x":60.})).unwrap();
        assert_eq!(red(&Snapshot::new(&w, size, None)), 0);
        w.call("doc.place", json!({"id":"f2","x":8.})).unwrap();
        w.call(
            "doc.fit",
            json!({"a":"f1","b":"f2","declared":0.5,"tolerance":0.05}),
        )
        .unwrap();
        assert_eq!(red(&Snapshot::new(&w, size, None)), 2);
    }
}
