//! A body a statement already built is not built again, and the key says when to build.
//!
//! The cache is derived data: every test here also checks that the body is the one a build with
//! no cache would have produced, because a fast wrong answer is not an increment.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use cadio_design::{Cache, Part};
use cadio_model::commands::{BooleanParams, Command, CreateBodyParams, CreateProfileParams};

fn scratch(tag: &str) -> Cache {
    let dir = std::env::temp_dir().join(format!("cadio-rebuild-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Cache::new(dir)
}

fn box_command(width: f64, height: f64, below: f64, above: f64) -> Command {
    Command::CreateBody(CreateBodyParams {
        width,
        height,
        below,
        above,
        name: None,
        plane: None,
    })
}

/// A plate, a pocket cut into it, and the boolean that leaves the pocket: three statements,
/// where the last reads the first two.
fn tray(pocket_below: f64) -> Part {
    Part::new("tray")
        .feature("wall", box_command(120.0, 160.0, 10.0, 10.0))
        .expect("one distinct id")
        .feature("pocket", box_command(40.0, 40.0, pocket_below, 12.0))
        .expect("one distinct id")
        .feature(
            "cut",
            Command::Boolean(BooleanParams {
                a: "tray/wall".to_owned(),
                b: "tray/pocket".to_owned(),
                operation: "difference".to_owned(),
                ..Default::default()
            }),
        )
        .expect("one distinct id")
}

/// A part of `count` boxes, each its own statement, the last one `last` wide.
fn boxes(count: usize, last: f64) -> Part {
    let mut part = Part::new("stack");
    for index in 0..count {
        let width = if index + 1 == count {
            last
        } else {
            10.0 + index as f64 * 0.01
        };
        part = part
            .feature(&format!("box{index}"), box_command(width, 10.0, 1.0, 1.0))
            .expect("one distinct id");
    }
    part
}

#[test]
fn a_warm_cache_builds_nothing_and_answers_the_same_body() {
    let cache = scratch("warm");
    let part = tray(6.0);
    let cold = part.body_with(Some(&cache)).expect("a cold build");
    assert_eq!((cold.rebuilt, cold.reused), (3, 0));
    assert_eq!(cold.words(), "built 3 of 3 features");

    let warm = part.body_with(Some(&cache)).expect("a warm build");
    assert_eq!((warm.rebuilt, warm.reused), (0, 3));
    assert_eq!(warm.body, cold.body);
}

#[test]
fn a_changed_parameter_rebuilds_that_feature_and_its_downstream() {
    let cache = scratch("changed");
    let before = tray(6.0).body_with(Some(&cache)).expect("a cold build");
    let after = tray(9.0).body_with(Some(&cache)).expect("a warm build");

    // The plate did not change, so it is answered; the pocket changed, and the boolean read it.
    assert_eq!((after.rebuilt, after.reused), (2, 1));
    assert_ne!(after.body, before.body);

    // And the answer is the one a build with no cache gives.
    let fresh = tray(9.0).body().expect("a fresh build");
    assert_eq!(after.body, fresh);
}

#[test]
fn an_unrelated_change_leaves_the_rest_alone() {
    let cache = scratch("unrelated");
    let first = boxes(12, 10.11);
    first.body_with(Some(&cache)).expect("a cold build");
    let build = boxes(12, 99.0)
        .body_with(Some(&cache))
        .expect("a warm build");
    // Twelve statements, one rewritten: the eleven others are answered from the cache.
    assert_eq!((build.rebuilt, build.reused), (1, 11));
    assert_eq!(build.body, boxes(12, 99.0).body().expect("a fresh build"));
}

#[test]
fn a_program_of_a_hundred_and_twenty_statements_rebuilds_one() {
    let cache = scratch("long");
    // Two statements with the same parameters are one entry, so the last box is a width of its
    // own on the first run.
    let cold = boxes(120, 10.555)
        .body_with(Some(&cache))
        .expect("a cold build");
    assert_eq!((cold.rebuilt, cold.reused), (120, 0));

    let edited = boxes(120, 77.0);
    let warm = edited.body_with(Some(&cache)).expect("a warm build");
    assert_eq!((warm.rebuilt, warm.reused), (1, 119));
    assert_eq!(warm.body, edited.body().expect("a fresh build"));
}

#[test]
fn a_corrupt_entry_is_a_miss_rather_than_an_answer() {
    let cache = scratch("corrupt");
    let part = tray(6.0);
    let cold = part.body_with(Some(&cache)).expect("a cold build");
    // Every entry is overwritten with text that is not a body.
    let dir = std::env::temp_dir().join(format!("cadio-rebuild-corrupt-{}", std::process::id()));
    for entry in std::fs::read_dir(&dir).expect("the cache directory") {
        let path = entry.expect("an entry").path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            std::fs::write(&path, "not a body").expect("a corrupt entry");
        }
    }
    let again = part.body_with(Some(&cache)).expect("a rebuild");
    assert_eq!(
        (again.rebuilt, again.reused),
        (3, 0),
        "a bad entry is not trusted"
    );
    assert_eq!(again.body, cold.body);
}

#[test]
fn a_placement_is_not_part_of_the_key() {
    // Where a part sits is not part of how its body is built, so moving it costs nothing and
    // the body comes back placed.
    let cache = scratch("placement");
    let part = tray(6.0);
    part.body_with(Some(&cache)).expect("a cold build");
    let moved = tray(6.0).placed(cadio_design::Placement::at(
        cadio_design::mm(30.0),
        cadio_design::mm(0.0),
        cadio_design::mm(0.0),
    ));
    let build = moved.body_with(Some(&cache)).expect("a warm build");
    assert_eq!((build.rebuilt, build.reused), (0, 3));
    assert_eq!(
        build.body,
        tray(6.0)
            .body()
            .expect("a fresh build")
            .translated([30.0, 0.0, 0.0])
    );
}

/// A cache has a size, and past it the bodies written longest ago go: what that costs is a
/// rebuild on the next run, never a wrong answer.
#[test]
fn a_cache_keeps_its_size_and_pays_for_it_with_misses() {
    let dir = std::env::temp_dir().join(format!("cadio-rebuild-capacity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = Cache::with_capacity(&dir, 3);

    // Six parts, each one statement with its own width, so each is its own entry.
    let part = |index: usize| {
        Part::new("stack")
            .feature("box", box_command(10.0 + index as f64, 10.0, 1.0, 1.0))
            .expect("one distinct id")
    };
    for index in 0..6 {
        part(index).body_with(Some(&cache)).expect("a build");
        // The bound holds after every write, not only at the end.
        assert!(cache.len() <= 3, "{} entries", cache.len());
    }
    // Six distinct bodies into a cache of three: the directory is at its bound, not under it.
    assert_eq!(cache.len(), 3, "the cache sits at its bound");

    // The newest is still answered; the oldest was evicted and is built again.
    let newest = part(5).body_with(Some(&cache)).expect("a build");
    assert_eq!((newest.rebuilt, newest.reused), (0, 1));
    let oldest = part(0).body_with(Some(&cache)).expect("a build");
    assert_eq!(
        (oldest.rebuilt, oldest.reused),
        (1, 0),
        "an evicted body is rebuilt rather than answered wrongly"
    );
    assert_eq!(oldest.body, part(0).body().expect("a fresh build"));
}

/// Two runs that miss the same key at the same time build it once between them: the second waits
/// on the key and answers from what the first wrote.
#[test]
fn two_runs_building_one_key_do_not_both_build_it() {
    use cadio_design::{Cache, Part};
    let dir = std::env::temp_dir().join(format!("cadio-lock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = Cache::new(&dir);
    let build = || {
        let part = Part::new("plate")
            .feature("wall", cadio_design::body_command(20.0, 30.0, 2.0, 2.0))
            .expect("a body");
        part.body_with(Some(&cache)).expect("a body").rebuilt
    };
    let (first, second) = std::thread::scope(|scope| {
        let one = scope.spawn(build);
        let other = scope.spawn(build);
        (one.join().unwrap(), other.join().unwrap())
    });
    assert_eq!(
        first + second,
        1,
        "one of the two built it, the other answered"
    );
    assert_eq!(cache.len(), 1, "one entry for one key");
    let locks = std::fs::read_dir(&dir)
        .expect("the cache directory")
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "lock"))
        .count();
    assert_eq!(locks, 0, "the key is released when the body is written");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two *processes* that miss the same key at the same moment build it once between them.
///
/// The part is one feature whose build is a window rather than an instant — a thousand-point
/// outline is about a sixth of a second in a test build — and the workers wait for one file the
/// parent writes after both are spawned, so they start together. Without a lock a process can
/// hold across processes, both build and the log holds two lines: that is the failure this
/// checks for.
#[test]
fn two_processes_missing_one_key_at_once_build_it_once() {
    let heavy = || {
        let ring: Vec<[f64; 2]> = (0..1000usize)
            .map(|index| {
                let angle = std::f64::consts::TAU * index as f64 / 1000.0;
                let radius = 40.0 + 5.0 * (angle * 17.0).sin();
                [radius * angle.cos(), radius * angle.sin()]
            })
            .collect();
        Part::new("heavy")
            .feature(
                "outline",
                Command::CreateProfile(CreateProfileParams {
                    projections: Vec::new(),
                    points: ring,
                    arcs: Vec::new(),
                    dimensions: Vec::new(),
                    holes: Vec::new(),
                    width: 0.0,
                    height: 0.0,
                    below: 2.0,
                    above: 2.0,
                    at: 0.0,
                    name: None,
                    plane: Some("xy".to_owned()),
                }),
            )
            .expect("a part")
    };

    // The worker's half: wait for the starting file, then build the one key and say whether it
    // built it or answered from what another process wrote.
    if let Some(worker_dir) = std::env::var_os("CADIO_LOCK_WORKER") {
        let dir = std::path::PathBuf::from(worker_dir);
        let start = dir.join("start");
        let waited = std::time::Instant::now();
        while !start.exists() {
            assert!(
                waited.elapsed() < std::time::Duration::from_secs(30),
                "the parent never started the race"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let cache = Cache::new(&dir);
        let built = heavy().body_with(Some(&cache)).expect("a body");
        if built.rebuilt > 0 {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("builds.log"))
                .expect("the build log");
            std::io::Write::write_all(&mut file, b"built\n").expect("a line");
        }
        return;
    }

    let dir = std::env::temp_dir().join(format!("cadio-lock-race-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a cache directory");
    let mut children = Vec::new();
    for _ in 0..2 {
        children.push(
            std::process::Command::new(std::env::current_exe().expect("this binary"))
                .args([
                    "--exact",
                    "two_processes_missing_one_key_at_once_build_it_once",
                    "--nocapture",
                ])
                .env("CADIO_LOCK_WORKER", &dir)
                .env("CADIO_DATA_HOME", dir.join("data"))
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .expect("a worker starts"),
        );
    }
    // Both are waiting; the file that lets them go is written once, after both exist.
    std::fs::write(dir.join("start"), b"go").expect("the starting file");
    for child in children {
        let answered = child.wait_with_output().expect("the worker finishes");
        assert!(
            answered.status.success(),
            "a worker answered: {}",
            String::from_utf8_lossy(&answered.stderr)
        );
    }

    let logged = std::fs::read_to_string(dir.join("builds.log"))
        .map(|text| text.lines().count())
        .unwrap_or(0);
    assert_eq!(
        logged, 1,
        "one of the two processes built the key and the other answered from that write: \
         {logged} builds logged"
    );
    let cache = Cache::new(&dir);
    assert_eq!(cache.len(), 1, "one entry for one key");
    let locks = std::fs::read_dir(&dir)
        .expect("the cache directory")
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "lock"))
        .count();
    assert_eq!(locks, 0, "the key is released when the body is written");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_projected_profile_drives_later_extrusions_even_when_the_sketch_body_is_cached() {
    use cadio_design::{LoftSection, Plane, Sketch, part::ExtrudeToLimitOptions};
    use cadio_kernel::mass::volume;

    let cache = scratch("projection");
    let plate = |width| Part::new("mount").box_("plate", width, 20., 2., 2.);
    let body = plate(20.).body().unwrap();
    let edge = body
        .edges
        .iter()
        .find(|edge| {
            let [a, b] = edge.vertices.map(|id| body.vertex(id).unwrap().point);
            a.y == -10. && b.y == -10. && a.x < b.x
        })
        .unwrap()
        .id
        .value();
    for width in [20., 30.] {
        let rib = plate(width).sketch(
            "rib",
            Sketch::on(Plane::XY)
                .closed_loop([[-10., -10.], [10., -10.], [0., 0.]])
                .project_edge("plate", edge, Some(0), Some(1))
                .extrude(1., 1.),
        );
        let initial = rib.body_with(Some(&cache)).unwrap();
        assert!((volume(&initial.body) - width * 10.).abs() < 1e-6);
        let extended = rib.extrude_to_limit(
            "extend",
            LoftSection::feature("rib"),
            ExtrudeToLimitOptions::new().offset(8.),
        );
        for storage in [None, Some(&cache)] {
            let build = extended.body_with(storage).unwrap();
            let actual = volume(&build.body);
            assert!(
                (actual - width * 40.).abs() < 1e-6,
                "width {width}, volume {actual}"
            );
            if storage.is_some() {
                assert_eq!(build.reused, 2);
            }
        }
    }
}
