use super::*;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

const BASE: &str = "https://github.com/thinksmart-systems/cadio/releases";
fn fetch(url: &str, dest: &Path, allow_file: bool, timeout_secs: u32) -> Result<()> {
    let parsed = Url::parse(url)?;
    if allow_file && parsed.scheme() == "file" {
        fs::copy(
            parsed.to_file_path().ok().context("invalid file URL")?,
            dest,
        )?;
        return Ok(());
    }
    ensure!(
        parsed.scheme() == "https",
        "release downloads require HTTPS"
    );
    run(Command::new("curl")
        .args(["-q", "-gfsSL", "--proto", "=https"])
        .args(["--proto-redir", "=https"])
        .args(["--connect-timeout", "10", "--max-time"])
        .arg(timeout_secs.to_string())
        .args(["--speed-limit", "1024", "--speed-time", "60"])
        .args(["--retry", "1", "-o"])
        .arg(dest)
        .arg("--")
        .arg(url))
}

fn report(args: &Args, result: &Value, target: &str) {
    let v = result["version"].as_str().unwrap_or_default();
    let c = result["channel"].as_str().unwrap_or_default();
    if args.json {
        println!("{result}")
    } else if result["available"] == true {
        println!("Available Cadio {v} ({c}) for {target}")
    } else {
        println!("Cadio {v} is up to date ({c})")
    }
}

impl Install {
    pub(super) fn resolve(
        &self,
        args: &Args,
        scratch: &Path,
        home: &Path,
    ) -> Result<Option<(PathBuf, String)>> {
        let channel = &self.channel;
        let target = format!("{}-{}", env::consts::ARCH, platform::TRIPLE);
        let pin = args
            .version
            .as_ref()
            .map(|s| s.strip_prefix('v').unwrap_or(s));
        let file = if channel == "beta" {
            "beta.json"
        } else {
            "latest.json"
        };
        let default = if let Some(pin) = pin {
            version(pin)?;
            format!("{BASE}/download/v{pin}/{file}")
        } else if channel == "beta" {
            format!("{BASE}/download/beta/{file}")
        } else {
            format!("{BASE}/latest/download/{file}")
        };
        let url = args.manifest_url.as_ref().unwrap_or(&default);
        let local = url.starts_with("file:");
        let cache = platform::cache(home)
            .join("updater")
            .join(format!("{channel}.json"));
        let key = json!([url, self.prior["version"], self.prior["installed_channel"]]);
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        if args.passive
            && regular(&cache)
            && cache.metadata().is_ok_and(|m| m.len() <= 65536)
            && let Ok(data) = read(&cache)
            && data["key"] == key
            && let Some(then) = data["checked_at"].as_u64()
            && now
                .checked_sub(then)
                .is_some_and(|age| age < if channel == "beta" { 3600 } else { 21600 })
        {
            let result = &data["result"];
            if result["available"].is_boolean()
                && result["channel"] == *channel
                && result["version"]
                    .as_str()
                    .is_some_and(|s| version(s).is_ok())
            {
                report(args, result, &target);
                return Ok(None);
            }
        }
        let path = scratch.join("manifest");
        if let Some(manifest) = &args.bootstrap_manifest {
            fs::copy(manifest, &path)?;
        } else {
            fetch(url, &path, local, 180)?;
        }
        let manifest = read(&path)?;
        let raw = manifest["version"].as_str().context("missing version")?;
        let next = version(raw)?;
        ensure!(
            manifest["product"] == "cadio"
                && manifest["schema_version"] == 1
                && manifest["channel"] == *channel
                && (channel == "beta") == !next.pre.is_empty()
                && pin.is_none_or(|p| p == raw),
            "release metadata mismatch"
        );
        let asset = &manifest["targets"][&target];
        let expected = asset["sha256"]
            .as_str()
            .context("missing target checksum")?;
        ensure!(
            expected.len() == 64
                && expected
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "invalid artifact checksum"
        );
        ensure!(
            !cfg!(target_os = "macos") || asset["notarized"] == true,
            "manifest does not declare a notarized public release"
        );
        let current = self.prior["version"].as_str();
        let available = pin.is_some()
            || self.prior["installed_channel"] != *channel
            || current.map(version).transpose()?.is_none_or(|v| next > v);
        if args.check || args.dry_run || !available {
            let result = json!({"available":available,"version":if available {raw}else{current.unwrap_or(raw)},"channel":channel});
            if args.installed_app.is_some()
                && args.check
                && pin.is_none()
                && !args.dry_run
                && let Some(parent) = cache.parent()
                && fs::create_dir_all(parent).is_ok()
            {
                let _ = transaction::write(
                    &cache,
                    &json!({"key":key,"checked_at":now,"result":result}),
                );
            }
            report(args, &result, &target);
            return Ok(None);
        }
        let download = scratch.join("archive");
        let archive = if let Some(p) = &args.bootstrap_archive {
            p
        } else {
            fetch(
                asset["url"].as_str().context("missing URL")?,
                &download,
                local,
                1800,
            )?;
            &download
        };
        ensure!(digest(archive)? == expected, "archive checksum mismatch");
        platform::unpack(archive, scratch)?;
        let app = scratch.join(platform::APP);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let helper = app.join(platform::EXE).with_file_name("cadio-installer");
            ensure!(
                regular(&helper) && helper.metadata()?.permissions().mode() & 0o111 != 0,
                "release lacks native installer"
            );
        }
        #[cfg(windows)]
        {
            let helper = app
                .join(platform::EXE)
                .with_file_name(platform::HELPER_NAME);
            ensure!(regular(&helper), "release lacks native installer");
            platform::verify_pe_executable(&helper)?;
        }
        let (bundle_id, _) = inspect(&app)?;
        bundle_matches_manifest(
            &bundle_id,
            raw,
            channel,
            manifest["commit"].as_str(),
            manifest["target_sha"].as_str(),
        )?;
        Ok(Some((app, raw.to_owned())))
    }
}
