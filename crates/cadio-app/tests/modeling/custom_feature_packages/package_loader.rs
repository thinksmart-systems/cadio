//! Offline deterministic integration tests for SHA-256-pinned external `.rs` custom feature
//! package loading at the `cadio-app` host boundary (`LocalFile`, `LocalDirectory`, bare `Git`
//! repo, and loopback `HTTP` server), plus static safety and command-channel policy refusals.

use std::f64::consts::PI;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::thread;

use cadio_app::agent::{Host, Request};
use cadio_app::plugins::{
    CustomFeaturePluginHost, PackageLoadPolicy, PackageSource, PluginError,
    abi::MAX_DSL_SOURCE_BYTES, validate_dsl_source_safety,
};
use cadio_app::session::{Session, UiSnapshot};
use cadio_kernel::{mass, validate};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{active_output_body, strict_registry};

const SAMPLE_SPACER_RS: &str = r#"//! @cadio-feature
//! type_id: acme.dsl/pinned_spacer
//! version: 1.0.0
//! display_name: Pinned Spacer
//! category: mechanical
//! summary: Cylindrical spacer verifying SHA-256 pinned loading (comments may mention unsafe or std::fs).
//!
//! @param od | Outer Dia | length | min=10 | max=60 | default=20 | unit=mm
//! @param id | Inner Dia | length | min=3 | max=40 | default=8 | unit=mm
//! @param height | Height | length | min=2 | max=40 | default=10 | unit=mm
//! @require od - id >= 4.0 | Wall thickness too thin

#[param(range = 10.0..=60.0)]
const od: f64 = 20.0;
#[param(range = 3.0..=40.0)]
const id: f64 = 8.0;
#[param(range = 2.0..=40.0)]
const height: f64 = 10.0;

pub fn pinned_spacer() -> Part {
    Part::new("pinned_spacer")
        .cylinder("outer", od * 0.5, height)
        .cylinder("bore", id * 0.5, height + 4.0)
        .cut("pinned_spacer", "outer", "bore")
}
"#;

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn expected_spacer_volume(od: f64, id: f64, height: f64) -> f64 {
    PI * ((od * 0.5).powi(2) - (id * 0.5).powi(2)) * height
}

fn run_git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Cadio Test")
        .env("GIT_AUTHOR_EMAIL", "test@usecad.io")
        .env("GIT_COMMITTER_NAME", "Cadio Test")
        .env("GIT_COMMITTER_EMAIL", "test@usecad.io")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(args)
        .output()
        .unwrap_or_else(|err| panic!("failed to run git {args:?}: {err}"));
    assert!(
        output.status.success(),
        "git {args:?} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn static_safety_audit_refuses_unsafe_extern_io_and_compile_time_macros() {
    // Valid sample (even with comments mentioning `unsafe` and `std::fs`) passes cleanly.
    validate_dsl_source_safety(SAMPLE_SPACER_RS).expect("clean spacer DSL must pass audit");

    let malicious_cases: &[(&str, &str)] = &[
        (
            "unsafe block",
            "pub fn f() -> Part { unsafe { Part::new(\"x\") } }",
        ),
        (
            "extern block",
            "extern \"C\" { fn abort(); } pub fn f() -> Part { Part::new(\"x\") }",
        ),
        (
            "forbidden std::fs import",
            "use std::fs;\npub fn f() -> Part { Part::new(\"x\") }",
        ),
        (
            "qualified std::process call",
            "pub fn f() -> Part { let _ = std::process::Command::new(\"id\"); Part::new(\"x\") }",
        ),
        (
            "qualified std::net call",
            "pub fn f() -> Part { let _ = std::net::TcpStream::connect(\"127.0.0.1:80\"); Part::new(\"x\") }",
        ),
        (
            "include_str macro",
            "const SECRET: &str = include_str!(\"/etc/hosts\");\npub fn f() -> Part { Part::new(\"x\") }",
        ),
        (
            "env macro",
            "const HOME_DIR: &str = env!(\"PATH\");\npub fn f() -> Part { Part::new(\"x\") }",
        ),
    ];

    for (label, code) in malicious_cases {
        let err = validate_dsl_source_safety(code)
            .expect_err(&format!("{label} must be refused by static safety audit"));
        assert!(
            matches!(err, PluginError::DisallowedSourceConstruct { .. }),
            "{label}: expected DisallowedSourceConstruct, got {err:?}"
        );
    }

    // Also verify registration through CustomFeaturePluginHost refuses unsafe source.
    let unsafe_pkg = SAMPLE_SPACER_RS.replace(
        "Part::new(\"pinned_spacer\")",
        "unsafe { Part::new(\"pinned_spacer\") }",
    );
    let mut host = CustomFeaturePluginHost::empty();
    let err = host
        .register_dsl_source(&unsafe_pkg)
        .expect_err("unsafe DSL package must refuse registration");
    assert!(matches!(err, PluginError::DisallowedSourceConstruct { .. }));
    assert!(!host.contains("acme.dsl/pinned_spacer"));
}

#[test]
fn pinned_local_file_and_directory_loading_enforces_sha256_and_blocks_escapes() {
    let tmp = super::super::support::TempDirGuard::new("cadio-pinned-local");
    let pkg_dir = tmp.path("pkg_single");
    fs::create_dir_all(&pkg_dir).expect("create pkg_single");
    let file_path = pkg_dir.join("pinned_spacer.rs");
    fs::write(&file_path, SAMPLE_SPACER_RS).expect("write spacer");
    let good_sha = sha256_hex(SAMPLE_SPACER_RS.as_bytes());
    let wrong_sha = "0".repeat(64);
    let policy = PackageLoadPolicy::default();

    // 1. Local file load with valid `sha256:` prefixed uppercase digest succeeds and builds geometry.
    let mut host = CustomFeaturePluginHost::empty();
    let info = host
        .load_pinned_package(
            &PackageSource::LocalFile {
                path: file_path.clone(),
                sha256: format!("SHA256:{}", good_sha.to_ascii_uppercase()),
            },
            &policy,
        )
        .expect("load pinned local file");
    assert_eq!(info.type_id, "acme.dsl/pinned_spacer");
    assert_eq!(info.sha256, good_sha);

    // 2. Digest mismatch refuses without mutating host.
    let mut host2 = CustomFeaturePluginHost::empty();
    let err = host2
        .load_pinned_package(
            &PackageSource::LocalFile {
                path: file_path.clone(),
                sha256: wrong_sha.clone(),
            },
            &policy,
        )
        .expect_err("mismatched sha256 must refuse");
    assert!(matches!(err, PluginError::DigestMismatch { .. }));
    assert!(!host2.contains("acme.dsl/pinned_spacer"));

    // 3. Invalid digest syntax refuses cleanly.
    let err = host2
        .load_pinned_package(
            &PackageSource::LocalFile {
                path: file_path.clone(),
                sha256: "not-a-valid-hex-digest".to_owned(),
            },
            &policy,
        )
        .expect_err("malformed digest must refuse");
    assert!(matches!(err, PluginError::InvalidDigest(_)));

    // 4. Local directory with single `.rs` file (`entry: None`) loads cleanly.
    let info_dir = host2
        .load_pinned_package(
            &PackageSource::LocalDirectory {
                dir: pkg_dir.clone(),
                entry: None,
                sha256: good_sha.clone(),
            },
            &policy,
        )
        .expect("load single-file package dir");
    assert_eq!(info_dir.type_id, "acme.dsl/pinned_spacer");

    // 5. Multi-file directory refuses ambiguous `entry: None` and succeeds with explicit `entry`.
    let multi_dir = tmp.path("pkg_multi");
    fs::create_dir_all(multi_dir.join("parts")).expect("create multi_dir/parts");
    fs::write(multi_dir.join("a.rs"), SAMPLE_SPACER_RS).expect("write a.rs");
    fs::write(multi_dir.join("b.rs"), SAMPLE_SPACER_RS).expect("write b.rs");
    fs::write(multi_dir.join("parts/spacer.rs"), SAMPLE_SPACER_RS).expect("write parts/spacer.rs");

    let ambig = host2
        .load_pinned_package(
            &PackageSource::LocalDirectory {
                dir: multi_dir.clone(),
                entry: None,
                sha256: good_sha.clone(),
            },
            &policy,
        )
        .expect_err("ambiguous directory without entry must refuse");
    assert!(matches!(ambig, PluginError::PackageFetchFailed { .. }));

    let explicit = host2
        .load_pinned_package(
            &PackageSource::LocalDirectory {
                dir: multi_dir.clone(),
                entry: Some("parts/spacer.rs".to_owned()),
                sha256: good_sha.clone(),
            },
            &policy,
        )
        .expect("explicit nested entry must load");
    assert_eq!(explicit.type_id, "acme.dsl/pinned_spacer");

    // 6. Path traversal (`..`) and absolute entry paths refuse with `InsecureSource`.
    for bad_entry in ["../pkg_single/pinned_spacer.rs", "/etc/passwd.rs"] {
        let err = host2
            .load_pinned_package(
                &PackageSource::LocalDirectory {
                    dir: multi_dir.clone(),
                    entry: Some(bad_entry.to_owned()),
                    sha256: good_sha.clone(),
                },
                &policy,
            )
            .expect_err(&format!("entry `{bad_entry}` must refuse"));
        assert!(
            matches!(err, PluginError::InsecureSource(_)),
            "expected InsecureSource for `{bad_entry}`, got {err:?}"
        );
    }

    // 7. Symlink escaping the package directory refuses with `InsecureSource`.
    #[cfg(unix)]
    {
        let escape_link = multi_dir.join("escape.rs");
        std::os::unix::fs::symlink(&file_path, &escape_link).expect("create escape symlink");
        let err = host2
            .load_pinned_package(
                &PackageSource::LocalDirectory {
                    dir: multi_dir.clone(),
                    entry: Some("escape.rs".to_owned()),
                    sha256: good_sha,
                },
                &policy,
            )
            .expect_err("symlink escaping package dir must refuse");
        assert!(
            matches!(err, PluginError::InsecureSource(_)),
            "expected InsecureSource for symlink escape, got {err:?}"
        );
    }
}

#[test]
fn pinned_bare_git_repo_loader_verifies_commit_tag_sha256_and_security_refusals() {
    let tmp = super::super::support::TempDirGuard::new("cadio-pinned-git");
    let work_repo = tmp.path("work");
    let bare_repo = tmp.path("origin.git");
    fs::create_dir_all(work_repo.join("packages")).expect("create work repo");
    fs::create_dir_all(&bare_repo).expect("create bare repo");

    run_git(&work_repo, &["init", "--quiet"]);
    fs::write(work_repo.join("packages/spacer.rs"), SAMPLE_SPACER_RS).expect("write spacer.rs");
    run_git(&work_repo, &["add", "packages/spacer.rs"]);
    run_git(
        &work_repo,
        &["commit", "--quiet", "-m", "Add pinned spacer"],
    );
    run_git(&work_repo, &["tag", "v1.0.0"]);
    let commit_sha = run_git(&work_repo, &["rev-parse", "HEAD"]);
    assert_eq!(commit_sha.len(), 40);

    run_git(&bare_repo, &["init", "--quiet", "--bare"]);
    let bare_url = format!("file://{}", bare_repo.display());
    run_git(
        &work_repo,
        &[
            "push",
            "--quiet",
            &bare_url,
            "HEAD:refs/heads/main",
            "refs/tags/v1.0.0",
        ],
    );

    let good_sha = sha256_hex(SAMPLE_SPACER_RS.as_bytes());
    let wrong_sha = "f".repeat(64);

    // 1. Production default policy refuses `file://` Git URLs.
    let mut host = CustomFeaturePluginHost::empty();
    let err = host
        .load_pinned_package(
            &PackageSource::Git {
                repo_url: bare_url.clone(),
                git_ref: commit_sha.clone(),
                file_path: "packages/spacer.rs".to_owned(),
                sha256: good_sha.clone(),
            },
            &PackageLoadPolicy::default(),
        )
        .expect_err("default policy must refuse file:// git repos");
    assert!(matches!(err, PluginError::InsecureSource(_)));

    // 2. Opt-in offline local-git policy succeeds for BOTH exact commit SHA and pinned tag.
    let offline_policy = PackageLoadPolicy {
        allow_local_git: true,
        ..PackageLoadPolicy::default()
    };
    let info_tag = host
        .load_pinned_package(
            &PackageSource::Git {
                repo_url: bare_url.clone(),
                git_ref: "v1.0.0".to_owned(),
                file_path: "packages/spacer.rs".to_owned(),
                sha256: good_sha.clone(),
            },
            &offline_policy,
        )
        .expect("load pinned git tag");
    assert_eq!(info_tag.type_id, "acme.dsl/pinned_spacer");
    assert_eq!(info_tag.sha256, good_sha);

    let mut host_commit = CustomFeaturePluginHost::empty();
    let info_commit = host_commit
        .load_pinned_package(
            &PackageSource::Git {
                repo_url: bare_url.clone(),
                git_ref: commit_sha.clone(),
                file_path: "packages/spacer.rs".to_owned(),
                sha256: good_sha.clone(),
            },
            &offline_policy,
        )
        .expect("load pinned git commit");
    assert_eq!(info_commit.type_id, "acme.dsl/pinned_spacer");

    // Verify loaded package actually lowers into exact B-Rep geometry inside a Session.
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session
        .custom_feature_plugin_host_mut()
        .set_load_policy(offline_policy.clone());
    registry
        .call(
            "doc.register_custom_feature",
            json!({
                "git": bare_url,
                "git_ref": commit_sha,
                "git_path": "packages/spacer.rs",
                "sha256": good_sha
            }),
            &mut session,
            &ui,
        )
        .expect("register git package via command");
    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "acme.dsl/pinned_spacer",
                "id": "sp1",
                "params": { "od": 24.0, "id": 10.0, "height": 12.0 }
            }),
            &mut session,
            &ui,
        )
        .expect("apply git-loaded package");
    let body = active_output_body(&session, "sp1");
    validate::validate(body).expect("git-loaded spacer B-Rep valid");
    let vol = mass::volume(body);
    let exp = expected_spacer_volume(24.0, 10.0, 12.0);
    assert!(
        (vol - exp).abs() < 0.1,
        "git-loaded spacer vol {vol} vs {exp}"
    );

    // 3. Wrong digest, missing ref, option injection, and `ext::` transport refuse cleanly.
    let err_sha = host_commit
        .load_pinned_package(
            &PackageSource::Git {
                repo_url: bare_url.clone(),
                git_ref: "v1.0.0".to_owned(),
                file_path: "packages/spacer.rs".to_owned(),
                sha256: wrong_sha,
            },
            &offline_policy,
        )
        .expect_err("mismatched git digest must refuse");
    assert!(matches!(err_sha, PluginError::DigestMismatch { .. }));

    let err_ref = host_commit
        .load_pinned_package(
            &PackageSource::Git {
                repo_url: bare_url,
                git_ref: "v9.9.9-missing".to_owned(),
                file_path: "packages/spacer.rs".to_owned(),
                sha256: good_sha.clone(),
            },
            &offline_policy,
        )
        .expect_err("missing git ref must refuse");
    assert!(matches!(err_ref, PluginError::PackageFetchFailed { .. }));

    let err_ext = host_commit
        .load_pinned_package(
            &PackageSource::Git {
                repo_url: "ext::sh -c touch% /tmp/pwn".to_owned(),
                git_ref: "v1.0.0".to_owned(),
                file_path: "packages/spacer.rs".to_owned(),
                sha256: good_sha.clone(),
            },
            &offline_policy,
        )
        .expect_err("ext:: git protocol must refuse");
    assert!(matches!(err_ext, PluginError::InsecureSource(_)));

    let err_trav = host_commit
        .load_pinned_package(
            &PackageSource::Git {
                repo_url: "https://example.com/repo.git".to_owned(),
                git_ref: "v1.0.0".to_owned(),
                file_path: "../secret.rs".to_owned(),
                sha256: good_sha,
            },
            &offline_policy,
        )
        .expect_err("git path traversal must refuse");
    assert!(matches!(err_trav, PluginError::InsecureSource(_)));
}

#[test]
fn pinned_loopback_http_loader_enforces_tls_policy_sha256_size_and_status_codes() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback http server");
    let addr = listener.local_addr().expect("local addr");
    let body_ok = SAMPLE_SPACER_RS.as_bytes().to_vec();
    let good_sha = sha256_hex(&body_ok);
    let wrong_sha = "a".repeat(64);

    // Handle up to 5 deterministic requests then exit cleanly.
    let server = thread::spawn(move || {
        for _ in 0..5 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut req_buf = [0u8; 1024];
            let n = stream.read(&mut req_buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            let path = req
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            match path {
                "/ok/spacer.rs" => {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body_ok.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(&body_ok);
                }
                "/huge.rs" => {
                    let huge = vec![b'A'; MAX_DSL_SOURCE_BYTES + 2048];
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        huge.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(&huge);
                }
                _ => {
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found",
                    );
                }
            }
        }
    });

    let ok_url = format!("http://{addr}/ok/spacer.rs");
    let missing_url = format!("http://{addr}/missing.rs");
    let huge_url = format!("http://{addr}/huge.rs");

    // 1. Default policy refuses plaintext HTTP even on loopback.
    let mut host = CustomFeaturePluginHost::empty();
    let err_default = host
        .load_pinned_package(
            &PackageSource::HttpsUrl {
                url: ok_url.clone(),
                sha256: good_sha.clone(),
            },
            &PackageLoadPolicy::default(),
        )
        .expect_err("default policy must refuse plaintext http://");
    assert!(matches!(err_default, PluginError::InsecureSource(_)));

    // 2. Even with `allow_loopback_http: true`, non-loopback HTTP is strictly refused.
    let loopback_policy = PackageLoadPolicy {
        allow_loopback_http: true,
        ..PackageLoadPolicy::default()
    };
    for bad_url in [
        "http://example.com/spacer.rs",
        "http://8.8.8.8:80/spacer.rs",
        "ftp://example.com/spacer.rs",
    ] {
        let err = host
            .load_pinned_package(
                &PackageSource::HttpsUrl {
                    url: bad_url.to_owned(),
                    sha256: good_sha.clone(),
                },
                &loopback_policy,
            )
            .expect_err(&format!("{bad_url} must be refused"));
        assert!(matches!(err, PluginError::InsecureSource(_)));
    }

    // 3. Valid loopback HTTP fetch + SHA-256 verification succeeds (req #1).
    let info = host
        .load_pinned_package(
            &PackageSource::HttpsUrl {
                url: ok_url.clone(),
                sha256: good_sha.clone(),
            },
            &loopback_policy,
        )
        .expect("loopback HTTP pinned load");
    assert_eq!(info.type_id, "acme.dsl/pinned_spacer");
    assert_eq!(info.sha256, good_sha);

    // 4. Digest mismatch on loopback HTTP refuses cleanly (req #2).
    let err_sha = host
        .load_pinned_package(
            &PackageSource::HttpsUrl {
                url: ok_url.clone(),
                sha256: wrong_sha,
            },
            &loopback_policy,
        )
        .expect_err("HTTP digest mismatch must refuse");
    assert!(matches!(err_sha, PluginError::DigestMismatch { .. }));

    // 5. HTTP 404 refuses with PackageFetchFailed (req #3).
    let err_404 = host
        .load_pinned_package(
            &PackageSource::HttpsUrl {
                url: missing_url,
                sha256: good_sha.clone(),
            },
            &loopback_policy,
        )
        .expect_err("HTTP 404 must refuse");
    assert!(matches!(err_404, PluginError::PackageFetchFailed { .. }));

    // 6. Oversized HTTP body refuses cleanly (req #4).
    let err_huge = host
        .load_pinned_package(
            &PackageSource::HttpsUrl {
                url: huge_url,
                sha256: good_sha.clone(),
            },
            &loopback_policy,
        )
        .expect_err("oversized HTTP payload must refuse");
    assert!(matches!(err_huge, PluginError::InvalidDslPackage(_)));

    // 7. End-to-end `doc.register_custom_feature` with `url` + `sha256` (req #5).
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session
        .custom_feature_plugin_host_mut()
        .set_load_policy(loopback_policy);
    let reg = registry
        .call(
            "doc.register_custom_feature",
            json!({ "url": ok_url, "sha256": good_sha }),
            &mut session,
            &ui,
        )
        .expect("register loopback HTTP package via command")
        .result;
    assert_eq!(reg["type_id"], json!("acme.dsl/pinned_spacer"));
    registry
        .call(
            "doc.apply_custom_feature",
            json!({ "type_id": "acme.dsl/pinned_spacer", "id": "http_sp1", "params": {} }),
            &mut session,
            &ui,
        )
        .expect("apply HTTP-loaded package");
    let vol = mass::volume(active_output_body(&session, "http_sp1"));
    assert!((vol - expected_spacer_volume(20.0, 8.0, 10.0)).abs() < 0.1);

    // 8. Missing `sha256` on `url` or `git` via command refuses explicitly.
    let no_pin = registry.call(
        "doc.register_custom_feature",
        json!({ "url": "https://example.com/spacer.rs" }),
        &mut session,
        &ui,
    );
    assert!(no_pin.is_err(), "url without sha256 pin must refuse");

    let _ = server.join();
}

#[test]
fn host_channel_register_custom_feature_enforces_allow_paths_and_sha256_for_rs_directories() {
    let tmp = super::super::support::TempDirGuard::new("cadio-host-rs-dir");
    let pkg_dir = tmp.path("pkg");
    fs::create_dir_all(pkg_dir.join("src")).expect("create pkg/src");
    fs::write(pkg_dir.join("src/spacer.rs"), SAMPLE_SPACER_RS).expect("write spacer");
    let good_sha = sha256_hex(SAMPLE_SPACER_RS.as_bytes());
    let mut host = Host::new();

    // Empty `allow_paths` refuses directory load with `path_refused`.
    let denied = host.call(Request {
        id: "doc.register_custom_feature".to_owned(),
        params: json!({
            "path": pkg_dir.display().to_string(),
            "entry": "src/spacer.rs",
            "sha256": good_sha
        }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(!denied.ok);
    assert_eq!(
        denied.error.as_ref().and_then(|e| e["kind"].as_str()),
        Some("path_refused")
    );

    // Allowed directory + matching sha256 registers cleanly.
    let allowed = host.call(Request {
        id: "doc.register_custom_feature".to_owned(),
        params: json!({
            "path": pkg_dir.display().to_string(),
            "entry": "src/spacer.rs",
            "sha256": good_sha
        }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![pkg_dir.clone()],
    });
    assert!(allowed.ok, "allowed directory load failed: {allowed:?}");
    assert_eq!(
        allowed.result.as_ref().unwrap()["type_id"],
        json!("acme.dsl/pinned_spacer")
    );

    // Allowed directory + wrong sha256 refuses cleanly.
    let mismatch = host.call(Request {
        id: "doc.register_custom_feature".to_owned(),
        params: json!({
            "path": pkg_dir.display().to_string(),
            "entry": "src/spacer.rs",
            "sha256": "1".repeat(64)
        }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![pkg_dir],
    });
    assert!(!mismatch.ok, "wrong sha256 via Host must refuse");
}
