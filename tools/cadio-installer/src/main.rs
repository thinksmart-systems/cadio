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
fn inspect(bundle: &Path) -> Result<(String, String)> {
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
    let raw = platform::identity(bundle)?;
    version(&raw)?;
    Ok((raw, digest(&exe)?))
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
            let (v, hash) = inspect(&self.app)?;
            ensure!(
                self.prior["version"] == v && self.prior["binary_sha256"] == hash,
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
    let candidate = if let Some(path) = &args.local {
        ensure!(
            install.prior["public"] != true && install.prior["team"].is_null(),
            "development bundles cannot replace a public installation"
        );
        path.to_owned()
    } else {
        let Some(path) = install.resolve(&args, scratch.path(), &home)? else {
            return Ok(());
        };
        path
    };
    let (v, hash) = inspect(&candidate)?;
    if args.check || args.dry_run {
        println!(
            "Cadio {v} ({}) -> {}, CLI {}",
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
    install.commit(&candidate, &v, &hash, public, team)?;
    println!(
        "Installed Cadio {v} ({}) at {}; CLI {}",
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
