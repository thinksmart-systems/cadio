//! One installer transaction for the public bootstrap, CLI and desktop.
use anyhow::{Context, Result, ensure};
use clap::Parser;
use semver::Version;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::Command,
};

mod feed;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod platform;
mod transaction;

#[derive(Parser)]
#[command(about = "Install or update Cadio and its CLI")]
struct Args {
    #[arg(long,value_parser=["stable","beta"])]
    channel: Option<String>,
    #[arg(long)]
    version: Option<String>,
    #[arg(long, conflicts_with = "installed_app")]
    app_dir: Option<PathBuf>,
    #[arg(long, alias = "install-dir")]
    bin_dir: Option<PathBuf>,
    #[arg(long)]
    manifest_url: Option<String>,
    #[arg(long,conflicts_with_all=["manifest_url","version","bootstrap_archive"])]
    local: Option<PathBuf>,
    #[arg(long)]
    dry_run: bool,
    #[arg(long)]
    check: bool,
    #[arg(long,hide=true,requires_all=["check","installed_app"],conflicts_with_all=["version","local"])]
    passive: bool,
    #[arg(long)]
    json: bool,
    #[arg(long, hide = true)]
    installed_app: Option<PathBuf>,
    #[arg(long, hide = true)]
    bootstrap_archive: Option<PathBuf>,
    #[arg(long, hide = true)]
    bootstrap_manifest: Option<PathBuf>,
    command: Vec<String>,
}

fn version(raw: &str) -> Result<Version> {
    let v = Version::parse(raw)?;
    ensure!(v.build.is_empty(), "unexpected version metadata");
    if !v.pre.is_empty() {
        let numbers = v
            .pre
            .strip_prefix("beta.")
            .context("expected beta version")?;
        ensure!(
            numbers.split('.').count() <= 2
                && numbers
                    .split('.')
                    .all(|s| s.bytes().all(|b| b.is_ascii_digit())),
            "invalid beta version"
        );
    }
    Ok(v)
}

fn read(path: &Path) -> Result<Value> {
    Ok(serde_json::from_reader(
        File::open(path).with_context(|| path.display().to_string())?,
    )?)
}
fn digest(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}
fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd
        .status()
        .with_context(|| format!("failed to run {:?}", cmd.get_program()))?;
    ensure!(
        status.success(),
        "{:?} exited with {status}",
        cmd.get_program()
    );
    Ok(())
}
fn is_symlink_entry(path: &Path) -> bool {
    #[cfg(windows)]
    {
        platform::is_symlink_or_reparse(path)
    }
    #[cfg(not(windows))]
    {
        path.is_symlink()
    }
}

fn user_home() -> Result<PathBuf> {
    #[cfg(windows)]
    {
        env::var_os("USERPROFILE")
            .or_else(|| env::var_os("HOME"))
            .map(PathBuf::from)
            .context("USERPROFILE missing")
    }
    #[cfg(not(windows))]
    {
        env::var_os("HOME")
            .map(PathBuf::from)
            .context("HOME missing")
    }
}

fn default_bin_dir(home: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        platform::default_bin_dir(home)
    }
    #[cfg(not(windows))]
    {
        home.join(".local/bin")
    }
}

fn cli_name() -> &'static str {
    #[cfg(windows)]
    {
        platform::CLI_NAME
    }
    #[cfg(not(windows))]
    {
        "cadio"
    }
}

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) && !is_symlink_entry(path)
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct BundleIdentity {
    version: String,
    commit: Option<String>,
}

fn valid_commit_hex(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if (7..=40).contains(&trimmed.len()) && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(trimmed.to_ascii_lowercase())
    } else {
        None
    }
}

fn commit_matches(bundle_commit: &str, manifest_commit: &str) -> bool {
    let Some(a) = valid_commit_hex(bundle_commit) else {
        return false;
    };
    let Some(b) = valid_commit_hex(manifest_commit) else {
        return false;
    };
    a.starts_with(&b) || b.starts_with(&a)
}

fn bundle_version_compatible(release_version: &Version, bundle_version: &Version) -> bool {
    if bundle_version == release_version {
        return true;
    }
    !release_version.pre.is_empty()
        && bundle_version.pre.is_empty()
        && bundle_version.major == release_version.major
        && bundle_version.minor == release_version.minor
        && bundle_version.patch == release_version.patch
}

fn bundle_matches_manifest(
    bundle: &BundleIdentity,
    manifest_version: &str,
    channel: &str,
    manifest_commit: Option<&str>,
    manifest_target_sha: Option<&str>,
    manifest_channel_neutral: Option<bool>,
) -> Result<()> {
    let bundle_v = version(&bundle.version)?;
    let manifest_v = version(manifest_version)?;
    ensure!(
        (channel == "beta") == !manifest_v.pre.is_empty(),
        "manifest version does not match release channel"
    );
    if manifest_channel_neutral == Some(false) {
        ensure!(
            bundle_v == manifest_v,
            "bundle version does not match manifest"
        );
    } else {
        ensure!(
            bundle_version_compatible(&manifest_v, &bundle_v),
            "bundle version does not match manifest"
        );
    }
    if let Some(bundle_commit) = bundle
        .commit
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(mc) = manifest_commit.map(str::trim).filter(|s| !s.is_empty()) {
            ensure!(
                commit_matches(bundle_commit, mc),
                "bundle commit does not match manifest"
            );
        }
        if let Some(ts) = manifest_target_sha.map(str::trim).filter(|s| !s.is_empty()) {
            ensure!(
                commit_matches(bundle_commit, ts),
                "bundle commit does not match manifest target_sha"
            );
        }
    }
    Ok(())
}

fn inspect(bundle: &Path) -> Result<(BundleIdentity, String)> {
    let exe = bundle.join(platform::EXE);
    #[cfg(unix)]
    let executable_ok = {
        use std::os::unix::fs::PermissionsExt;
        exe.metadata()?.permissions().mode() & 0o111 != 0
    };
    #[cfg(windows)]
    let executable_ok = exe
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    ensure!(
        !is_symlink_entry(bundle)
            && bundle.is_dir()
            && regular(&exe)
            && executable_ok
            && exe.canonicalize()?.starts_with(bundle.canonicalize()?),
        "invalid Cadio executable"
    );
    let identity = platform::identity(bundle)?;
    version(&identity.version)?;
    Ok((identity, digest(&exe)?))
}

// Resolve aliases such as macOS /var even when the final directories do not exist.
fn destination(path: PathBuf) -> Result<PathBuf> {
    let full = std::path::absolute(path)?;
    for dir in full.ancestors() {
        if dir.try_exists()? {
            let mut resolved = dir.canonicalize()?;
            resolved.extend(full.strip_prefix(dir)?.components());
            return Ok(resolved);
        }
    }
    anyhow::bail!("no accessible parent directory")
}

struct Install {
    app: PathBuf,
    cli: PathBuf,
    receipt: PathBuf,
    prior: Value,
    channel: String,
}
impl Install {
    fn open(args: &Args, home: &Path) -> Result<Self> {
        let dir = if let Some(app) = &args.installed_app {
            ensure!(
                !is_symlink_entry(app) && app.file_name() == Some(platform::APP.as_ref()),
                "unexpected installed application path"
            );
            app.canonicalize()?
                .parent()
                .context("missing app directory")?
                .to_owned()
        } else {
            destination(
                args.app_dir
                    .clone()
                    .unwrap_or_else(|| platform::default_dir(home)),
            )?
        };
        let receipt = dir.join(".cadio-install.json");
        let prior = Self::record(&receipt)?;
        ensure!(
            args.installed_app.is_none() || !prior.is_null(),
            "no managed installation here; use the installer"
        );
        let bin = destination(
            args.bin_dir
                .clone()
                .or_else(|| prior["bin_dir"].as_str().map(PathBuf::from))
                .unwrap_or_else(|| default_bin_dir(home)),
        )?;
        ensure!(
            prior.is_null() || prior["bin_dir"] == bin.to_str().context("invalid CLI path")?,
            "installation already owns a different CLI entry"
        );
        let channel = args
            .channel
            .as_deref()
            .or(prior["channel"].as_str())
            .unwrap_or("stable")
            .to_owned();
        ensure!(
            matches!(channel.as_str(), "stable" | "beta"),
            "unknown release channel"
        );
        let this = Self {
            app: dir.join(platform::APP),
            cli: bin.join(cli_name()),
            receipt,
            prior,
            channel,
        };
        this.verify()?;
        Ok(this)
    }
    fn record(path: &Path) -> Result<Value> {
        ensure!(
            !is_symlink_entry(path),
            "refusing symlinked installation record"
        );
        if !path.try_exists()? {
            return Ok(Value::Null);
        }
        ensure!(regular(path), "invalid receipt");
        let record = read(path)?;
        ensure!(
            record["product"] == "cadio"
                && record["version"].is_string()
                && record["channel"].is_string(),
            "invalid installation record"
        );
        if let Some(raw_bundle_version) = record.get("bundle_version").filter(|v| !v.is_null()) {
            let bv = raw_bundle_version
                .as_str()
                .context("invalid installation record")?;
            let rv = record["version"]
                .as_str()
                .context("invalid installation record")?;
            ensure!(
                bundle_version_compatible(&version(rv)?, &version(bv)?),
                "invalid installation record"
            );
        }
        Ok(record)
    }
    fn verify(&self) -> Result<()> {
        ensure!(
            Self::record(&self.receipt)? == self.prior,
            "installation changed; retry"
        );
        let managed = !self.prior.is_null();
        ensure!(
            !is_symlink_entry(&self.app) && self.app.try_exists()? == managed,
            "refusing to replace an unowned or missing app"
        );
        if managed {
            let (bundle_id, hash) = inspect(&self.app)?;
            let expected_bundle = self.prior["bundle_version"]
                .as_str()
                .or_else(|| self.prior["version"].as_str());
            ensure!(
                expected_bundle == Some(bundle_id.version.as_str())
                    && self.prior["binary_sha256"] == hash,
                "installed app differs from receipt"
            );
        }
        #[cfg(unix)]
        if self.cli.is_symlink() || self.cli.try_exists()? {
            ensure!(
                managed
                    && self.cli.is_symlink()
                    && self.cli.read_link()? == self.app.join(platform::EXE),
                "refusing to replace an unowned CLI"
            );
        }
        #[cfg(windows)]
        platform::verify_cli(
            &self.cli,
            &self.app.join(platform::EXE),
            managed,
            &self.prior,
        )?;
        Ok(())
    }
}

fn execute(args: Args) -> Result<()> {
    let home = user_home()?;
    let install = Install::open(&args, &home)?;
    if !args.command.is_empty() {
        ensure!(
            args.installed_app.is_some() && args.command[0] == "channel" && args.command.len() <= 2,
            "usage: cadio update channel [stable|beta]"
        );
        if let Some(new) = args.command.get(1) {
            ensure!(matches!(new.as_str(), "stable" | "beta"), "unknown channel");
            let _lock = install.lock()?;
            let mut updated = install.prior.clone();
            updated["channel"] = json!(new);
            transaction::write(&install.receipt, &updated)?;
            println!("{new}");
        } else {
            println!("{}", install.channel);
        }
        return Ok(());
    }
    let scratch = tempfile::tempdir()?;
    let (candidate, manifest_version) = if let Some(path) = &args.local {
        ensure!(
            install.prior["public"] != true && install.prior["team"].is_null(),
            "development bundles cannot replace a public installation"
        );
        (path.to_owned(), None)
    } else {
        let Some((path, version)) = install.resolve(&args, scratch.path(), &home)? else {
            return Ok(());
        };
        (path, Some(version))
    };
    let (bundle_id, hash) = inspect(&candidate)?;
    let release_version = manifest_version.unwrap_or_else(|| bundle_id.version.clone());
    if args.check || args.dry_run {
        println!(
            "Cadio {release_version} ({}) -> {}, CLI {}",
            install.channel,
            install.app.display(),
            install.cli.display()
        );
        return Ok(());
    }
    let public = args.local.is_none();
    let team = if public {
        platform::signature(&candidate)?
    } else {
        None
    };
    ensure!(
        install.prior["team"].is_null() || install.prior["team"] == json!(team),
        "release signing team changed"
    );
    install.commit(
        &candidate,
        &release_version,
        &bundle_id.version,
        &hash,
        public,
        team,
    )?;
    println!(
        "Installed Cadio {release_version} ({}) at {}; CLI {}",
        install.channel,
        install.app.display(),
        install.cli.display()
    );
    Ok(())
}
fn main() {
    if let Err(e) = execute(Args::parse()) {
        eprintln!("Cadio install: {e:#}");
        std::process::exit(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_neutral_and_legacy_bundles_match_manifests_fail_closed() {
        let neutral = BundleIdentity {
            version: "0.1.0".into(),
            commit: Some("e1e932c".into()),
        };
        let transition_beta = BundleIdentity {
            version: "0.1.0-beta.20261226.240".into(),
            commit: Some("e1e932c".into()),
        };
        let full_sha = "e1e932c800000000000000000000000000000000";

        // Channel-neutral beta and promoted stable both pass with matching commit.
        bundle_matches_manifest(
            &neutral,
            "0.1.0-beta.20261226.241",
            "beta",
            Some("e1e932c"),
            Some(full_sha),
            Some(true),
        )
        .expect("channel-neutral beta matches prerelease manifest");
        bundle_matches_manifest(
            &neutral,
            "0.1.0",
            "stable",
            Some("e1e932c"),
            Some(full_sha),
            None,
        )
        .expect("promoted stable matches stable manifest");

        // Legacy/transition beta matches exact beta version, and refuses neutral bundle when channel_neutral=false.
        bundle_matches_manifest(
            &transition_beta,
            "0.1.0-beta.20261226.240",
            "beta",
            Some("e1e932c"),
            Some(full_sha),
            Some(false),
        )
        .expect("transition beta matches exact manifest");
        assert!(
            bundle_matches_manifest(
                &neutral,
                "0.1.0-beta.20261226.240",
                "beta",
                Some("e1e932c"),
                Some(full_sha),
                Some(false),
            )
            .is_err(),
            "explicit channel_neutral=false manifest must reject neutral bundle"
        );

        // Reject beta bundle under stable manifest.
        assert!(
            bundle_matches_manifest(&transition_beta, "0.1.0", "stable", None, None, None).is_err(),
            "beta bundle must be refused for stable channel"
        );
        // Reject mismatched beta prerelease bundle.
        assert!(
            bundle_matches_manifest(
                &transition_beta,
                "0.1.0-beta.20261226.241",
                "beta",
                None,
                None,
                Some(true),
            )
            .is_err(),
            "different beta bundle must be refused"
        );
        // Reject base SemVer mismatch on channel-neutral beta.
        assert!(
            bundle_matches_manifest(
                &neutral,
                "0.1.1-beta.20261226.241",
                "beta",
                None,
                None,
                Some(true),
            )
            .is_err(),
            "wrong base version must be refused"
        );
        // Reject commit mismatch.
        assert!(
            bundle_matches_manifest(
                &neutral,
                "0.1.0-beta.20261226.241",
                "beta",
                Some("deadbee"),
                None,
                Some(true),
            )
            .is_err(),
            "mismatched manifest commit must be refused"
        );
        assert!(
            bundle_matches_manifest(
                &neutral,
                "0.1.0",
                "stable",
                None,
                Some("deadbeef00000000000000000000000000000000"),
                None,
            )
            .is_err(),
            "mismatched manifest target_sha must be refused"
        );
    }

    #[test]
    fn two_hop_offline_legacy_client_upgrades_via_preserved_beta_json_then_beta_v2() {
        // Simulate an offline legacy client on v0.1.0-beta.20261225.239 when rolling `beta` has
        // already cut over to channel-neutral v0.1.0-beta.20261226.241 on `beta-v2.json`, while
        // `beta.json` remains preserved at the transition beta v0.1.0-beta.20261226.240.
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().canonicalize().expect("canonical temp dir");

        let legacy_feed = root.join("beta.json");
        let v2_feed = root.join("beta-v2.json");
        let full_sha_t = "1111111111111111111111111111111111111111";
        let full_sha_n = "2222222222222222222222222222222222222222";
        fs::write(
            &legacy_feed,
            json!({
                "schema_version": 1,
                "product": "cadio",
                "channel": "beta",
                "version": "0.1.0-beta.20261226.240",
                "channel_neutral": false,
                "commit": "1111111",
                "target_sha": full_sha_t
            })
            .to_string(),
        )
        .expect("write preserved beta.json");
        fs::write(
            &v2_feed,
            json!({
                "schema_version": 1,
                "product": "cadio",
                "channel": "beta",
                "version": "0.1.0-beta.20261226.241",
                "channel_neutral": true,
                "commit": "2222222",
                "target_sha": full_sha_n
            })
            .to_string(),
        )
        .expect("write beta-v2.json");

        // Hop 1 (legacy helper only knows beta.json and checks exact identity == manifest.version):
        let hop1_manifest = read(&legacy_feed).expect("legacy helper reads beta.json");
        let hop1_raw = hop1_manifest["version"].as_str().expect("hop1 version");
        assert!(
            version(hop1_raw).expect("hop1 semver")
                > version("0.1.0-beta.20261225.239").expect("old semver")
        );
        let transition_bundle = BundleIdentity {
            version: "0.1.0-beta.20261226.240".into(),
            commit: Some("1111111".into()),
        };
        assert_eq!(
            transition_bundle.version, hop1_raw,
            "legacy helper's strict inspect(&app).0 == raw passes on preserved transition beta"
        );
        bundle_matches_manifest(
            &transition_bundle,
            hop1_raw,
            "beta",
            hop1_manifest["commit"].as_str(),
            hop1_manifest["target_sha"].as_str(),
            hop1_manifest["channel_neutral"].as_bool(),
        )
        .expect("transition beta passes validation");

        // Hop 2 (updated helper installed by Hop 1 now fetches beta-v2.json and accepts neutral bundle):
        let hop2_manifest = read(&v2_feed).expect("updated helper reads beta-v2.json");
        let hop2_raw = hop2_manifest["version"].as_str().expect("hop2 version");
        assert!(version(hop2_raw).expect("hop2 semver") > version(hop1_raw).expect("hop1 semver"));
        let neutral_bundle = BundleIdentity {
            version: "0.1.0".into(),
            commit: Some("2222222".into()),
        };
        bundle_matches_manifest(
            &neutral_bundle,
            hop2_raw,
            "beta",
            hop2_manifest["commit"].as_str(),
            hop2_manifest["target_sha"].as_str(),
            hop2_manifest["channel_neutral"].as_bool(),
        )
        .expect("updated helper accepts channel-neutral beta from beta-v2.json");
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn channel_neutral_beta_receipt_verifies_and_upgrades_to_promoted_stable() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().canonicalize().expect("canonical temp dir");
        let apps = root.join("apps");
        let bin = root.join("bin");
        let home = root.join("home");
        fs::create_dir_all(&home).expect("home dir");

        let make_neutral_bundle = |name: &str, payload: &[u8]| -> PathBuf {
            let bundle = root.join(name).join(platform::APP);
            let exe = bundle.join(platform::EXE);
            fs::create_dir_all(exe.parent().expect("exe parent")).expect("exe dir");
            fs::write(&exe, payload).expect("write exe");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).expect("chmod exe");
            }
            #[cfg(target_os = "macos")]
            {
                let mut dict = plist::Dictionary::new();
                dict.insert(
                    "CFBundleIdentifier".into(),
                    "systems.thinksmart.cadio".into(),
                );
                dict.insert("CFBundleExecutable".into(), "cadio".into());
                dict.insert("CFBundlePackageType".into(), "APPL".into());
                dict.insert("CFBundleShortVersionString".into(), "0.1.0".into());
                dict.insert("CFBundleVersion".into(), "20261226.241".into());
                dict.insert("CadioBuildCommit".into(), "e1e932c".into());
                plist::Value::Dictionary(dict)
                    .to_file_xml(bundle.join("Contents/Info.plist"))
                    .expect("write plist");
            }
            #[cfg(not(target_os = "macos"))]
            {
                let share = bundle.join("share").join("cadio");
                fs::create_dir_all(&share).expect("share dir");
                fs::write(
                    share.join("release.json"),
                    r#"{"product":"cadio","version":"0.1.0","commit":"e1e932c"}"#,
                )
                .expect("write release.json");
            }
            bundle
        };

        #[cfg(target_os = "macos")]
        let payload = b"#!/bin/sh\necho cadio 0.1.0\n".as_slice();
        #[cfg(target_os = "linux")]
        let payload_vec = {
            let mut hdr = vec![0u8; 64];
            hdr[..6].copy_from_slice(b"\x7fELF\x02\x01");
            let machine: u16 = if env::consts::ARCH == "aarch64" {
                183
            } else {
                62
            };
            hdr[18..20].copy_from_slice(&machine.to_le_bytes());
            hdr
        };
        #[cfg(target_os = "linux")]
        let payload = payload_vec.as_slice();
        #[cfg(target_os = "windows")]
        let payload_vec = {
            let mut pe = vec![0u8; 128];
            pe[..2].copy_from_slice(b"MZ");
            pe[60..64].copy_from_slice(&64u32.to_le_bytes());
            pe[64..68].copy_from_slice(b"PE\0\0");
            let machine: u16 = if env::consts::ARCH == "aarch64" {
                0xAA64
            } else {
                0x8664
            };
            pe[68..70].copy_from_slice(&machine.to_le_bytes());
            pe
        };
        #[cfg(target_os = "windows")]
        let payload = payload_vec.as_slice();

        let neutral_bundle = make_neutral_bundle("beta-241", payload);
        let (bundle_id, hash) = inspect(&neutral_bundle).expect("inspect neutral bundle");
        assert_eq!(bundle_id.version, "0.1.0");
        assert_eq!(bundle_id.commit.as_deref(), Some("e1e932c"));

        let base_args = Args {
            channel: Some("beta".into()),
            version: None,
            app_dir: Some(apps.clone()),
            bin_dir: Some(bin.clone()),
            manifest_url: None,
            local: None,
            dry_run: false,
            check: false,
            passive: false,
            json: false,
            installed_app: None,
            bootstrap_archive: None,
            bootstrap_manifest: None,
            command: Vec::new(),
        };
        let install = Install::open(&base_args, &home).expect("open fresh install");
        install
            .commit(
                &neutral_bundle,
                "0.1.0-beta.20261226.241",
                &bundle_id.version,
                &hash,
                false,
                None,
            )
            .expect("commit channel-neutral beta");

        let receipt = read(&apps.join(".cadio-install.json")).expect("read beta receipt");
        assert_eq!(receipt["version"], "0.1.0-beta.20261226.241");
        assert_eq!(receipt["bundle_version"], "0.1.0");
        assert_eq!(receipt["installed_channel"], "beta");

        // Re-opening managed install verifies bundle_version ("0.1.0") + binary_sha256.
        let reopen_args = Args {
            channel: Some("stable".into()),
            installed_app: Some(apps.join(platform::APP)),
            app_dir: None,
            ..base_args
        };
        let managed = Install::open(&reopen_args, &home).expect("reopen neutral beta install");
        managed
            .commit(
                &neutral_bundle,
                "0.1.0",
                &bundle_id.version,
                &hash,
                false,
                None,
            )
            .expect("promote identical neutral bundle to stable");

        let stable_receipt = read(&apps.join(".cadio-install.json")).expect("read stable receipt");
        assert_eq!(stable_receipt["version"], "0.1.0");
        assert!(stable_receipt.get("bundle_version").is_none());
        assert_eq!(stable_receipt["installed_channel"], "stable");
    }
}
