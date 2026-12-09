//! Selection transitions, exercised through the crate's public interface.

use cadio_viewer::{EntityId, Pick, PickFilter, PickKind, Selection};

fn pick(entity: &str, kind: PickKind, index: usize) -> Pick {
    Pick {
        entity: EntityId::new(entity),
        kind,
        index,
        depth: 20.0,
    }
}

#[test]
fn hover_preselects_and_a_click_commits_it() {
    let mut selection = Selection::new(PickFilter::Both);
    let face = pick("body", PickKind::Face, 0);

    selection.hover(Some(face.clone()));
    assert_eq!(selection.preselect(), Some(&face));
    assert!(
        selection.picks().is_empty(),
        "hovering alone selects nothing"
    );

    selection.click(false);
    assert_eq!(
        selection.preselect(),
        None,
        "a click clears the preselect it committed"
    );
    assert_eq!(selection.picks().to_vec(), [face]);
}

#[test]
fn hovering_off_the_geometry_clears_the_preselect() {
    let mut selection = Selection::new(PickFilter::Both);
    let face = pick("body", PickKind::Face, 0);
    let edge = pick("body", PickKind::Edge, 0);

    selection.hover(Some(face.clone()));
    selection.hover(None);
    assert_eq!(selection.preselect(), None, "the pointer left the geometry");
    assert!(selection.picks().is_empty());

    selection.hover(Some(face));
    selection.click(false);
    selection.hover(Some(edge));
    assert_eq!(
        selection.picks().to_vec(),
        [pick("body", PickKind::Face, 0)],
        "preselecting elsewhere leaves the selection alone"
    );
    assert_eq!(
        selection.preselect().map(|preselected| preselected.kind),
        Some(PickKind::Edge)
    );
}

#[test]
fn shift_adds_to_and_removes_from_the_selection() {
    let mut selection = Selection::new(PickFilter::Both);
    let face = pick("body", PickKind::Face, 0);
    let edge = pick("body", PickKind::Edge, 3);

    selection.hover(Some(face.clone()));
    selection.click(false);
    selection.hover(Some(edge.clone()));
    selection.click(true);
    assert_eq!(
        selection.picks().to_vec(),
        [face.clone(), edge.clone()],
        "shift adds without dropping what was selected"
    );

    selection.hover(Some(face.clone()));
    selection.click(true);
    assert_eq!(
        selection.picks().to_vec(),
        std::slice::from_ref(&edge),
        "shift on an already selected pick removes it"
    );

    selection.hover(Some(face.clone()));
    selection.click(false);
    assert_eq!(
        selection.picks().to_vec(),
        [face],
        "a plain click replaces the selection"
    );
}

#[test]
fn escape_clears_the_preselect_before_the_selection() {
    let mut selection = Selection::new(PickFilter::Both);
    let face = pick("body", PickKind::Face, 0);

    selection.hover(Some(face.clone()));
    selection.click(false);
    selection.hover(Some(pick("body", PickKind::Edge, 0)));

    assert!(selection.escape(), "escape consumes the preselect first");
    assert_eq!(
        selection.preselect(),
        None,
        "the first escape clears the preselect"
    );
    assert_eq!(
        selection.picks().to_vec(),
        [face],
        "the first escape leaves the selection standing"
    );

    assert!(selection.escape(), "a second escape clears the selection");
    assert!(selection.picks().is_empty());

    assert!(
        !selection.escape(),
        "escape on an empty selection has nothing to clear"
    );
}

#[test]
fn a_click_on_empty_space_clears_the_selection() {
    let mut selection = Selection::new(PickFilter::Both);
    selection.hover(Some(pick("body", PickKind::Face, 0)));
    selection.click(false);
    selection.hover(Some(pick("other", PickKind::Edge, 1)));
    selection.click(true);

    selection.hover(None);
    selection.click(true);
    assert_eq!(
        selection.picks().len(),
        2,
        "a shift-click on empty space keeps the selection"
    );

    selection.click(false);
    assert!(
        selection.picks().is_empty(),
        "a click on empty space clears the selection"
    );
}

#[test]
fn changing_the_filter_drops_the_picks_it_no_longer_allows() {
    let mut selection = Selection::new(PickFilter::Both);
    let face = pick("body", PickKind::Face, 0);
    let edge = pick("body", PickKind::Edge, 1);
    selection.hover(Some(face));
    selection.click(false);
    selection.hover(Some(edge.clone()));
    selection.click(true);

    selection.hover(Some(pick("other", PickKind::Face, 2)));
    assert!(
        selection.set_filter(PickFilter::Edges),
        "switching to an edge filter drops the selected face"
    );
    assert_eq!(selection.filter(), PickFilter::Edges);
    assert_eq!(selection.picks().to_vec(), [edge]);
    assert_eq!(
        selection.preselect(),
        None,
        "a preselect the filter forbids is dropped too"
    );

    assert!(
        !selection.set_filter(PickFilter::Edges),
        "a filter that drops nothing reports no change"
    );
    assert!(
        !selection.set_filter(PickFilter::Both),
        "a wider filter drops nothing"
    );
    assert_eq!(
        selection.picks().len(),
        1,
        "a wider filter keeps what was selected"
    );
}

#[test]
fn a_selection_never_holds_the_same_geometry_twice() {
    let mut selection = Selection::new(PickFilter::Both);
    let face = pick("body", PickKind::Face, 0);
    let same_geometry = Pick {
        entity: face.entity.clone(),
        kind: face.kind,
        index: face.index,
        depth: 99.0,
    };

    selection.hover(Some(face.clone()));
    selection.click(false);
    selection.hover(Some(same_geometry));
    selection.click(true);

    assert!(
        selection.picks().is_empty(),
        "the same entity, kind and index is the same pick, so shift removed it"
    );

    selection.hover(Some(face.clone()));
    selection.click(false);
    selection.hover(Some(pick("body", PickKind::Edge, 0)));
    selection.click(true);
    assert_eq!(
        selection.picks().len(),
        2,
        "the same index of another kind is another pick"
    );
}
