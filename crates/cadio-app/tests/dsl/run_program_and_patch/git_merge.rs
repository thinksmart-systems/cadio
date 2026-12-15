use super::{Command, Document, TempDir, Value, build_saved_box_document, json, run_cadio_cli};

#[test]
fn git_driver_combines_independent_plate_edits_and_leaves_competing_versions_unmerged() {
    let dir = TempDir::new("git-plate");
    let file = "motor mount.cadio";
    let path = dir.path().join(file);
    let base = build_saved_box_document();
    let command = |args: &[&str]| {
        Command::new("git")
            .current_dir(dir.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", dir.path().join("no-config"))
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .args(args)
            .output()
            .unwrap()
    };
    let git = |args: &[&str]| {
        let out = command(args);
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "user.name", "CADIO"]);
    git(&[
        "config",
        "merge.cadio.driver",
        &format!("'{}' merge-driver %O %A %B %P", env!("CARGO_BIN_EXE_cadio")),
    ]);
    std::fs::write(dir.path().join(".gitattributes"), "*.cadio merge=cadio\n").unwrap();
    let commit = |label: &str, width: f64, height: f64| {
        let mut doc = Document::parse(&base).unwrap();
        doc.program[0].params["width"] = json!(width);
        doc.program[0].params["height"] = json!(height);
        std::fs::write(&path, doc.to_text()).unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", label]);
    };
    commit("base", 20., 30.);
    git(&["branch", "wide"]);
    git(&["branch", "other"]);
    commit("tall", 20., 40.);
    git(&["switch", "wide"]);
    commit("wide", 35., 30.);
    git(&["switch", "other"]);
    commit("other", 38., 30.);
    git(&["switch", "main"]);
    git(&["merge", "--no-edit", "wide"]);
    let mut target = cadio_app::session::driver::Driver::new();
    target.call("doc.open", json!({"path":path})).unwrap();
    let volume = target.call("observe.report", json!({})).unwrap().result["volume"]
        .as_f64()
        .unwrap();
    assert!((volume - 7000.).abs() < 1e-8, "{volume}");
    let before = std::fs::read(&path).unwrap();
    let conflict = command(&["merge", "--no-edit", "other"]);
    assert!(!conflict.status.success());
    assert!(
        String::from_utf8_lossy(&conflict.stderr).contains("h1.width"),
        "{conflict:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(git(&["ls-files", "-u"]).lines().count(), 3);
    // Keep the accepted height and deliberately choose the incoming width.
    let mut resolved = Document::parse(&git(&["show", &format!(":2:{file}")])).unwrap();
    let incoming = Document::parse(&git(&["show", &format!(":3:{file}")])).unwrap();
    resolved.program[0].params["width"] = incoming.program[0].params["width"].clone();
    std::fs::write(&path, resolved.to_text()).unwrap();
    let review = target
        .call("doc.patch", json!({"path":path}))
        .unwrap()
        .result;
    assert_eq!(review["changes"][0]["parameter"], "width");
    assert!((review["volume_after"].as_f64().unwrap() - 7600.).abs() < 1e-8);
    let annotation = json!({
        "base_digest":review["base_digest"], "expected_digest":review["digest"],
        "comments":[{"entity":"h1","parameter":"width","text":"Check clearance at 38 mm"}]
    });
    let annotated = target
        .call("doc.patch", json!({"path":path,"annotations":annotation}))
        .unwrap()
        .result;
    assert_eq!(
        annotated["changes"][0]["comments"],
        json!(["Check clearance at 38 mm"])
    );
    assert_eq!(annotated["digest"], review["digest"]);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), resolved.to_text());
    git(&["add", file]);
    git(&["commit", "--no-edit"]);
    assert!(git(&["ls-files", "-u"]).is_empty());
    assert_eq!(git(&["show", &format!("HEAD:{file}")]), resolved.to_text());
}

#[test]
fn git_driver_refuses_a_combination_that_breaks_only_the_inactive_variant() {
    let dir = TempDir::new("variant-merge");
    let mut base = Document::parse(&build_saved_box_document()).unwrap();
    base.parameters = [("span".into(), "70".into()), ("gap".into(), "10".into())].into();
    base.bindings.insert("h1.width".into(), "span - gap".into());
    let mut small = cadio_model::Configuration::default();
    small.parameters.insert("span".into(), 50.);
    base.configurations.insert("small".into(), small);
    let mut ours = base.clone();
    ours.configurations
        .get_mut("small")
        .unwrap()
        .parameters
        .insert("span".into(), 30.);
    let mut theirs = base.clone();
    theirs.parameters.insert("gap".into(), "40".into());
    for (name, doc) in [("base", &base), ("ours", &ours), ("theirs", &theirs)] {
        std::fs::write(dir.path().join(name), doc.to_text()).unwrap();
    }
    let out = run_cadio_cli(
        dir.path(),
        &dir.path().join("home"),
        &["merge-driver", "base", "ours", "theirs", "motor.cadio"],
    );
    assert!(!out.status.success(), "{out:?}");
    let response: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(response["conflict"]["target"], "small", "{response}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("ours")).unwrap(),
        ours.to_text()
    );
}

fn variant_plate() -> Document {
    let mut base = Document::parse(&build_saved_box_document()).unwrap();
    base.parameters.insert("span".into(), "60".into());
    base.bindings.insert("h1.width".into(), "span".into());
    let mut wide = cadio_model::Configuration::default();
    wide.parameters.insert("span".into(), 70.);
    base.configurations.insert("wide".into(), wide);
    base.configurations
        .insert("standard".into(), Default::default());
    base.active_configuration = Some("standard".into());
    base
}

#[test]
fn git_driver_keeps_default_dimensions_when_a_teammate_selects_another_variant() {
    let base = variant_plate();
    let mut ours = base.clone();
    ours.parameters.insert("span".into(), "65".into());
    check_variant_merge(base, ours);
}

#[test]
fn git_driver_accepts_a_family_that_only_builds_with_a_selected_row() {
    let mut base = variant_plate();
    base.parameters.insert("span".into(), "0".into());
    let set_width = |doc: &mut Document, width| {
        doc.configurations
            .get_mut("standard")
            .unwrap()
            .parameters
            .insert("span".into(), width);
    };
    set_width(&mut base, 60.);
    let mut ours = base.clone();
    set_width(&mut ours, 65.);
    check_variant_merge(base, ours);
}

fn check_variant_merge(base: Document, ours: Document) {
    let dir = TempDir::new("variant-selection");
    let mut theirs = base.clone();
    theirs.active_configuration = Some("wide".into());
    for (name, mut doc) in [("base", base), ("ours", ours), ("theirs", theirs)] {
        doc.resolve_bindings().unwrap();
        std::fs::write(dir.path().join(name), doc.to_text()).unwrap();
    }
    let out = run_cadio_cli(
        dir.path(),
        &dir.path().join("home"),
        &["merge-driver", "base", "ours", "theirs", "motor.cadio"],
    );
    assert!(out.status.success(), "{out:?}");
    let mut driver = cadio_app::session::driver::Driver::new();
    driver
        .call("doc.open", json!({"path":dir.path().join("ours")}))
        .unwrap();
    for width in [70., 65.] {
        let v = driver.call("observe.report", json!({})).unwrap().result["volume"]
            .as_f64()
            .unwrap();
        assert!((v - width * 30. * 5.).abs() < 1e-8);
        if width == 70. {
            driver
                .call("doc.activate_configuration", json!({"name":"standard"}))
                .unwrap();
        }
    }
}

#[test]
fn git_driver_resolves_pinned_links_from_the_document_not_the_git_scratch_file() {
    let dir = TempDir::new("git-assembly");
    let model = dir.path().join("parts");
    std::fs::create_dir(&model).unwrap();
    let leaf = model.join("plate.cadio");
    let path = model.join("mount.cadio");
    let plate = build_saved_box_document();
    std::fs::write(&leaf, &plate).unwrap();
    let mut driver = cadio_app::session::driver::Driver::new();
    driver.call("doc.save", json!({"path":path})).unwrap();
    driver
        .call(
            "doc.link_component",
            json!({"definition":"plate","path":"plate.cadio","place":true}),
        )
        .unwrap();
    driver.call("doc.save", json!({"path":path})).unwrap();
    let original = std::fs::read_to_string(&path).unwrap();
    let ours = dir.path().join("ours");
    for name in ["base", "ours", "theirs"] {
        std::fs::write(dir.path().join(name), &original).unwrap();
    }
    let merge = || {
        run_cadio_cli(
            dir.path(),
            &dir.path().join("home"),
            &[
                "merge-driver",
                "base",
                "ours",
                "theirs",
                "parts/mount.cadio",
            ],
        )
    };
    let accepted = merge();
    assert!(accepted.status.success(), "{accepted:?}");
    let before = std::fs::read(&ours).unwrap();
    let mut changed = Document::parse(&plate).unwrap();
    changed.program[0].params["width"] = json!(37.);
    std::fs::write(&leaf, changed.to_text()).unwrap();
    let refused = merge();
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("plate.cadio"),
        "{refused:?}"
    );
    assert_eq!(std::fs::read(ours).unwrap(), before);
    assert_eq!(std::fs::read_to_string(path).unwrap(), original);
}

#[test]
fn a_manual_resolution_must_pass_every_variant_and_receive_its_own_review() {
    let dir = TempDir::new("variant-resolution");
    let path = dir.path().join("plate.cadio");
    let mut doc = Document::parse(&build_saved_box_document()).unwrap();
    doc.parameters = [("span".into(), "70".into()), ("gap".into(), "10".into())].into();
    doc.bindings.insert("h1.width".into(), "span - gap".into());
    let mut small = cadio_model::Configuration::default();
    small.parameters.insert("span".into(), 30.);
    doc.configurations.insert("small".into(), small);
    let propose = |gap: &str| {
        let mut proposal = doc.clone();
        proposal.parameters.insert("gap".into(), gap.into());
        std::fs::write(&path, proposal.to_text()).unwrap();
    };
    let mut driver = cadio_app::session::driver::Driver::new();
    propose("10");
    let prior = driver
        .call("doc.patch", json!({"path":path}))
        .unwrap()
        .result;
    let apply = |review: &Value| {
        json!({
            "path":path, "base_digest":review["base_digest"], "expected_digest":review["digest"]
        })
    };
    let revision = driver.session().revision();
    propose("40");
    let refusal = driver.call("doc.patch", json!({"path":path})).unwrap_err();
    assert!(refusal.to_string().contains("small"), "{refusal}");
    let failure = driver.call("doc.apply_patch", apply(&prior)).unwrap_err();
    assert!(failure.to_string().contains("small"), "{failure}");

    propose("20");
    assert!(driver.call("doc.apply_patch", apply(&prior)).is_err());
    assert_eq!(driver.session().revision(), revision);
    assert_eq!(driver.session().undo_depth(), 0);
    let revised = driver
        .call("doc.patch", json!({"path":path}))
        .unwrap()
        .result;
    assert_ne!(prior["digest"], revised["digest"]);
    driver.call("doc.apply_patch", apply(&revised)).unwrap();
    assert_eq!(driver.session().undo_depth(), 1);
    assert_eq!(
        driver.call("observe.report", json!({})).unwrap().result["volume"],
        revised["volume_after"]
    );
}

#[test]
fn comments_belong_to_one_change_in_one_reviewed_pair() {
    let dir = TempDir::new("engineering-notes");
    let path = dir.path().join("mount.cadio");
    let mut doc = Document::parse(&build_saved_box_document()).unwrap();
    let mut driver = cadio_app::session::driver::Driver::new();
    std::fs::write(&path, doc.to_text()).unwrap();
    driver.call("doc.open", json!({"path":path})).unwrap();
    let revision = driver.session().revision();
    doc.program[0].params["width"] = json!(38.);
    doc.program[0].params["height"] = json!(42.);
    std::fs::write(&path, doc.to_text()).unwrap();
    let review = driver
        .call("doc.patch", json!({"path":path}))
        .unwrap()
        .result;
    let request = json!({"path":path,"annotations":{
        "base_digest":review["base_digest"],"expected_digest":review["digest"],
        "comments":[{"entity":"h1","parameter":"width","text":"Check clearance"}]
    }});
    let response = driver.call("doc.patch", request.clone()).unwrap().result;
    let changes = response["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    for c in changes {
        let expected = if c["parameter"] == "width" {
            json!(["Check clearance"])
        } else {
            json!([])
        };
        assert_eq!(c["comments"], expected);
    }
    for field in ["entity", "parameter", "text"] {
        let mut invalid = request.clone();
        invalid["annotations"]["comments"][0][field] = json!(" ");
        assert!(driver.call("doc.patch", invalid).is_err());
    }
    let mut expired = request.clone();
    expired["annotations"]["base_digest"] = json!("different");
    assert!(driver.call("doc.patch", expired).is_err());
    doc.program[0].params["width"] = json!(40.);
    std::fs::write(&path, doc.to_text()).unwrap();
    assert!(driver.call("doc.patch", request).is_err());
    assert_eq!(driver.session().revision(), revision);
}
