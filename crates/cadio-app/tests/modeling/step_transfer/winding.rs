//! Measure the signed volume encoded by the STEP box loops before a reader can
//! repair their orientation. Both the box and its cavity are centred at zero.
use super::{BTreeMap, Path, fs, references};
use cadio_model::Vector3;

pub(super) fn check_boxes(file: &Path, expected: &[f64]) {
    let text = fs::read_to_string(file).unwrap();
    let records: BTreeMap<_, _> = text
        .lines()
        .filter_map(|line| line.strip_prefix('#')?.split_once('='))
        .collect();
    let target = |record: &str, n| records[references(record).nth(n).unwrap()];
    let point = |edge: &str| {
        let start = usize::from(edge.ends_with(".F.);"));
        let vertex = target(target(edge, 0), start);
        let xyz = target(vertex, 0)
            .rsplit_once('(')
            .unwrap()
            .1
            .trim_end_matches("));");
        let mut values = xyz.split(',').map(|s| s.parse::<f64>().unwrap());
        Vector3::new(
            values.next().unwrap(),
            values.next().unwrap(),
            values.next().unwrap(),
        )
    };
    let mut volumes = Vec::new();
    for shell in records.values().filter(|s| s.starts_with("CLOSED_SHELL(")) {
        let faces: Vec<_> = references(shell).map(|id| records[id]).collect();
        if faces.len() != 6 {
            continue;
        }
        let mut volume = 0.;
        for face in faces {
            let bound = target(face, 0);
            let ring: Vec<_> = references(target(bound, 0))
                .map(|id| point(records[id]))
                .collect();
            assert_eq!(ring.len(), 4);
            let sign = if bound.ends_with(".F.);") { -1. } else { 1. };
            for pair in ring[1..].windows(2) {
                let v = sign * ring[0].dot(pair[0].cross(pair[1])) / 6.;
                assert!(v > 0., "inward triangle in {face}: {v}");
                volume += v;
            }
        }
        // BREP_WITH_VOIDS reverses an outward CLOSED_SHELL exactly once.
        volumes.push(volume);
    }
    volumes.sort_by(f64::total_cmp);
    assert_eq!(volumes.len(), expected.len());
    for (actual, wanted) in volumes.into_iter().zip(expected) {
        assert!((actual - wanted).abs() < 1e-8, "{actual} vs {wanted}");
    }
}
