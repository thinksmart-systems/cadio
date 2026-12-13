//! Selection and preselection as plain data.
//!
//! The host supplies pixels and modifiers and paints the resulting emphasis;
//! every transition lives here, so the parts that rot behind a window — a click
//! on empty space, a shift-click on something already selected, a filter hiding
//! a hit, two escapes in a row — are testable without one.

use crate::EntityId;
use crate::pick::{Pick, PickFilter};

/// A hover candidate, the committed picks and the filter they obey.
///
/// The picks are ordered as they were committed, so a later presentation layer
/// can show them in that order, and no two picks address the same entity, kind
/// and index.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    filter: PickFilter,
    preselect: Option<Pick>,
    picks: Vec<Pick>,
}

impl Selection {
    pub fn new(filter: PickFilter) -> Self {
        Self {
            filter,
            preselect: None,
            picks: Vec::new(),
        }
    }

    pub fn filter(&self) -> PickFilter {
        self.filter
    }

    /// The geometry under the pointer, emphasised but not committed.
    pub fn preselect(&self) -> Option<&Pick> {
        self.preselect.as_ref()
    }

    pub fn picks(&self) -> &[Pick] {
        &self.picks
    }

    /// Set or clear the preselect. Only the preselect changes.
    pub fn hover(&mut self, pick: Option<Pick>) {
        self.preselect = pick;
    }

    /// Commit the preselect, which a click is.
    ///
    /// `additive` is the shift-style click: it adds the preselect, or removes
    /// the selection's pick of the same geometry, and leaves the rest alone. A
    /// plain click replaces the selection with just the preselect. Both clear
    /// the preselect afterwards, and without a preselect a plain click clears
    /// the selection because the pointer is over empty space.
    pub fn click(&mut self, additive: bool) {
        let Some(candidate) = self.preselect.take() else {
            if !additive {
                self.picks.clear();
            }
            return;
        };
        if !additive {
            self.picks.clear();
            self.picks.push(candidate);
            return;
        }
        let existing = self
            .picks
            .iter()
            .position(|pick| pick.same_geometry(&candidate));
        match existing {
            Some(index) => {
                self.picks.remove(index);
            }
            None => self.picks.push(candidate),
        }
    }

    /// Escape clears the preselect first, then the selection, so a second
    /// escape is what empties a selection under the pointer.
    ///
    /// Reports whether it consumed the escape; `false` means both were already
    /// empty and the host may close something else with it.
    pub fn escape(&mut self) -> bool {
        if self.preselect.take().is_some() {
            return true;
        }
        if self.picks.is_empty() {
            return false;
        }
        self.picks.clear();
        true
    }

    /// Replace or extend the committed selection from a marquee box query.
    ///
    /// Clears any active preselect, drops picks disallowed by the current filter,
    /// and avoids duplicate entries addressing the same geometry.
    pub fn apply_box(&mut self, hits: Vec<Pick>, additive: bool) {
        self.preselect = None;
        if !additive {
            self.picks.clear();
        }
        for hit in hits {
            if !self.filter.allows(hit.kind) {
                continue;
            }
            if !self
                .picks
                .iter()
                .any(|existing| existing.same_geometry(&hit))
            {
                self.picks.push(hit);
            }
        }
    }

    /// Drop everything addressing one entity, which is what a host does when
    /// the entity goes away: a pick of geometry that no longer exists would keep
    /// pointing at nothing.
    pub fn forget(&mut self, entity: &EntityId) {
        if self
            .preselect
            .as_ref()
            .is_some_and(|pick| pick.entity == *entity)
        {
            self.preselect = None;
        }
        self.picks.retain(|pick| pick.entity != *entity);
    }

    /// Restrict what may be picked. Picks the new filter forbids are dropped, as
    /// is a preselect it forbids.
    ///
    /// Reports whether a committed pick was dropped, which is what a host has to
    /// tell the surfaces showing the selection.
    pub fn set_filter(&mut self, filter: PickFilter) -> bool {
        self.filter = filter;
        let held = self.picks.len();
        self.picks.retain(|pick| filter.allows(pick.kind));
        if self
            .preselect
            .as_ref()
            .is_some_and(|pick| !filter.allows(pick.kind))
        {
            self.preselect = None;
        }
        self.picks.len() != held
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pick::PickKind;

    fn pick(entity: &str, kind: PickKind, index: usize) -> Pick {
        Pick {
            entity: EntityId::new(entity),
            kind,
            index,
            depth: 10.0,
        }
    }

    #[test]
    fn changing_subentity_filters_retains_bodies_and_drops_ineligible_geometry() {
        let body = Pick::entity(EntityId::new("plate"));
        let face = pick("mount", PickKind::Face, 0);
        let edge = pick("mount", PickKind::Edge, 0);
        let mut selection = Selection::new(PickFilter::Both);
        selection.apply_box(vec![body.clone(), face.clone(), edge.clone()], false);
        selection.hover(Some(edge));
        assert!(selection.set_filter(PickFilter::Faces));
        assert_eq!(selection.picks(), &[body.clone(), face]);
        assert!(selection.preselect().is_none());
        assert!(selection.set_filter(PickFilter::Edges));
        assert_eq!(selection.picks(), std::slice::from_ref(&body));
        assert!(!selection.set_filter(PickFilter::Faces));
        assert_eq!(selection.picks(), &[body]);
    }

    #[test]
    fn apply_box_replaces_extends_dedups_and_enforces_filter() {
        let mut sel = Selection::new(PickFilter::Edges);
        sel.hover(Some(pick("f1", PickKind::Edge, 9)));
        sel.apply_box(
            vec![
                pick("f1", PickKind::Face, 0),
                pick("f1", PickKind::Edge, 1),
                pick("f1", PickKind::Edge, 1),
            ],
            false,
        );
        assert_eq!(sel.preselect(), None);
        assert_eq!(sel.picks(), &[pick("f1", PickKind::Edge, 1)]);

        sel.apply_box(
            vec![
                pick("f1", PickKind::Edge, 1),
                pick("f1", PickKind::Edge, 2),
                pick("f2", PickKind::Face, 0),
            ],
            true,
        );
        assert_eq!(
            sel.picks(),
            &[pick("f1", PickKind::Edge, 1), pick("f1", PickKind::Edge, 2)]
        );

        sel.apply_box(vec![pick("f2", PickKind::Edge, 0)], false);
        assert_eq!(sel.picks(), &[pick("f2", PickKind::Edge, 0)]);
    }
}
