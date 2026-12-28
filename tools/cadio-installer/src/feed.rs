use super::*;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

const BASE: &str = "https://github.com/thinksmart-systems/cadio/releases";
fn fetch_optional(url: &str, dest: &Path, allow_file: bool, timeout_secs: u32) -> Result<bool> {
    let parsed = Url::parse(url)?;
    if allow_file && parsed.scheme() == "file" {
        let src = parsed.to_file_path().ok().context("invalid file URL")?;
        return match fs::copy(&src, dest) {
            Ok(_) => Ok(true),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(err.into()),
        };
    }
    ensure!(
        parsed.scheme() == "https",
        "release downloads require HTTPS"
    );
    let output = Command::new("curl")
        .args(["-q", "-gsSL", "--proto", "=https"])
        .args(["--proto-redir", "=https"])
        .args(["--connect-timeout", "10", "--max-time"])
        .arg(timeout_secs.to_string())
        .args(["--speed-limit", "1024", "--speed-time", "60"])
        .args(["--retry", "1", "-w", "%{http_code}", "-o"])
        .arg(dest)
        .arg("--")
        .arg(url)
        .output()
        .context("failed to run \"curl\"")?;
    let code = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if output.status.success() && code.starts_with('2') && code.len() == 3 {
        return Ok(true);
    }
    let _ = fs::remove_file(dest);
    if output.status.success() && code == "404" {
        return Ok(false);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = stderr.trim();
    if !detail.is_empty() {
        anyhow::bail!("curl failed for {url} (HTTP {code}): {detail}");
    }
    anyhow::bail!(
        "curl failed for {url} (status {}, HTTP {code})",
        output.status
    );
}

fn fetch(url: &str, dest: &Path, allow_file: bool, timeout_secs: u32) -> Result<()> {
    let found = fetch_optional(url, dest, allow_file, timeout_secs)?;
    ensure!(found, "release asset not found (HTTP 404): {url}");
    Ok(())
}

fn fetch_manifest_with_fallback(
    primary_url: &str,
    fallback_url: Option<&str>,
    dest: &Path,
    allow_file: bool,
) -> Result<()> {
    if fetch_optional(primary_url, dest, allow_file, 180)? {
        return Ok(());
    }
    if let Some(fallback) = fallback_url {
        return fetch(fallback, dest, allow_file, 180);
    }
    anyhow::bail!("release manifest not found (HTTP 404): {primary_url}")
}

fn beta_feed_fallback(url: &str, channel: &str, pin: Option<&str>) -> Option<String> {
    if channel == "beta"
        && pin.is_none()
        && let Some(prefix) = url.strip_suffix("/beta-v2.json")
    {
        return Some(format!("{prefix}/beta.json"));
    }
    None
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
        let default = if let Some(pin) = pin {
            version(pin)?;
            let file = if channel == "beta" {
                "beta.json"
            } else {
                "latest.json"
            };
            format!("{BASE}/download/v{pin}/{file}")
        } else if channel == "beta" {
            // Prefer the v2 channel-neutral beta feed; fall back to legacy beta.json on 404.
            format!("{BASE}/download/beta/beta-v2.json")
        } else {
            format!("{BASE}/latest/download/latest.json")
        };
        let url = args.manifest_url.as_ref().unwrap_or(&default);
        let fallback = beta_feed_fallback(url, channel, pin);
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
            fetch_manifest_with_fallback(url, fallback.as_deref(), &path, local)?;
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
            manifest["channel_neutral"].as_bool(),
        )?;
        Ok(Some((app, raw.to_owned())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beta_feed_prefers_v2_and_falls_back_to_legacy_beta_json_on_404() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().canonicalize().expect("canonical temp dir");
        let v1_path = root.join("beta.json");
        let v2_path = root.join("beta-v2.json");
        let dest = root.join("fetched.json");

        fs::write(&v1_path, r#"{"version":"0.1.0-beta.20261226.240"}"#).expect("write v1");
        let primary_url = Url::from_file_path(&v2_path)
            .expect("v2 file url")
            .to_string();
        let fallback_url = beta_feed_fallback(&primary_url, "beta", None);
        assert_eq!(
            fallback_url.as_deref(),
            Some(Url::from_file_path(&v1_path).expect("v1 file url").as_str())
        );
        assert!(beta_feed_fallback(&primary_url, "beta", Some("0.1.0-beta.1")).is_none());
        assert!(beta_feed_fallback(&primary_url, "stable", None).is_none());

        // 1. When beta-v2.json is absent (404), falls back cleanly to beta.json.
        fetch_manifest_with_fallback(&primary_url, fallback_url.as_deref(), &dest, true)
            .expect("fallback to beta.json");
        assert_eq!(
            fs::read_to_string(&dest).expect("read fetched"),
            r#"{"version":"0.1.0-beta.20261226.240"}"#
        );

        // 2. Once beta-v2.json exists, prefers beta-v2.json over beta.json.
        fs::write(&v2_path, r#"{"version":"0.1.0-beta.20261226.241"}"#).expect("write v2");
        fetch_manifest_with_fallback(&primary_url, fallback_url.as_deref(), &dest, true)
            .expect("prefer beta-v2.json");
        assert_eq!(
            fs::read_to_string(&dest).expect("read fetched"),
            r#"{"version":"0.1.0-beta.20261226.241"}"#
        );
    }
}
