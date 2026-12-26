use super::*;
#[cfg(unix)]
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, symlink};
use tempfile::NamedTempFile;

pub(super) fn write(path: &Path, value: &Value) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(path.parent().context("missing parent")?)?;
    serde_json::to_writer(&mut tmp, value)?;
    writeln!(tmp)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

#[cfg(unix)]
pub(super) fn swap(from: &Path, to: &Path, replacing: bool) -> Result<()> {
    let flags = if replacing {
        RenameFlags::EXCHANGE
    } else {
        RenameFlags::NOREPLACE
    };
    renameat_with(CWD, from, CWD, to, flags)?;
    Ok(())
}

impl Install {
    pub(super) fn lock(&self) -> Result<File> {
        let lock_path = self.app.with_file_name(".cadio-install.lock");
        ensure!(
            !is_symlink_entry(&lock_path),
            "refusing symlinked installer lock"
        );
        let mut opts = File::options();
        opts.read(true).write(true).create(true);
        #[cfg(unix)]
        opts.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
        let lock = opts.open(&lock_path)?;
        lock.try_lock().context("another installer is running")?;
        self.verify()?;
        Ok(lock)
    }

    pub(super) fn commit(
        &self,
        source: &Path,
        release_version: &str,
        bundle_version: &str,
        hash: &str,
        public: bool,
        team: Option<String>,
    ) -> Result<()> {
        let dir = self.app.parent().context("missing app directory")?;
        let bin = self.cli.parent().context("missing bin directory")?;
        fs::create_dir_all(dir)?;
        fs::create_dir_all(bin)?;
        let _lock = self.lock()?;
        let stage = tempfile::Builder::new()
            .prefix(".cadio-stage-")
            .tempdir_in(dir)?;
        let staged = stage.path().join(platform::APP);
        ensure!(
            !stage
                .path()
                .canonicalize()?
                .starts_with(source.canonicalize()?),
            "destination inside source"
        );
        platform::copy(source, &staged)?;
        let (actual, digest) = inspect(&staged)?;
        ensure!(
            actual.version == bundle_version && digest == hash,
            "staged executable differs"
        );
        if public {
            ensure!(
                platform::signature(&staged)? == team,
                "staged signature differs"
            );
        }
        self.verify()?;
        let replacing = !self.prior.is_null();

        #[cfg(unix)]
        {
            swap(&staged, &self.app, replacing)?;
            let exe = self.app.join(platform::EXE);
            let mut linked = false;
            let result = (|| -> Result<()> {
                if !self.cli.is_symlink() {
                    symlink(&exe, &self.cli)?;
                    linked = true;
                }
                let mut record = json!({
                    "product": "cadio",
                    "version": release_version,
                    "channel": self.channel,
                    "installed_channel": self.channel,
                    "binary_sha256": hash,
                    "bin_dir": bin,
                    "team": team,
                    "public": public
                });
                if bundle_version != release_version {
                    record["bundle_version"] = json!(bundle_version);
                }
                platform::register(&exe, &self.prior, &mut record, |record| {
                    write(&self.receipt, record).context("receipt write failed")
                })
            })();
            if let Err(e) = result {
                if linked && self.cli.read_link().is_ok_and(|p| p == exe) {
                    let _ = fs::remove_file(&self.cli);
                }
                if let Err(restore) = swap(&self.app, &staged, replacing) {
                    let saved = stage.keep();
                    return Err(e.context(format!(
                        "rollback failed ({restore}); recovery directory {}",
                        saved.display()
                    )));
                }
                return Err(e);
            }
            Ok(())
        }

        #[cfg(windows)]
        {
            let backup = stage.path().join("Cadio.backup");
            let prior_cli_bytes = if replacing && regular(&self.cli) {
                Some(fs::read(&self.cli)?)
            } else {
                None
            };

            if replacing {
                fs::rename(&self.app, &backup)
                    .context("failed to move existing Cadio directory into rollback backup")?;
            } else {
                ensure!(
                    !self.app.try_exists()? && !is_symlink_entry(&self.app),
                    "refusing to overwrite existing destination"
                );
            }

            if let Err(err) = fs::rename(&staged, &self.app) {
                if replacing {
                    if let Err(restore) = fs::rename(&backup, &self.app) {
                        let saved = stage.keep();
                        return Err(anyhow::Error::from(err).context(format!(
                            "activation failed and rollback failed ({restore}); recovery directory {}",
                            saved.display()
                        )));
                    }
                }
                return Err(anyhow::Error::from(err).context("failed to activate staged bundle"));
            }

            let exe = self.app.join(platform::EXE);
            let mut cli_written = false;
            let result = (|| -> Result<()> {
                let cli_sha = platform::write_cli_shim(&self.cli, &exe)?;
                cli_written = true;
                let mut record = json!({
                    "product": "cadio",
                    "version": release_version,
                    "channel": self.channel,
                    "installed_channel": self.channel,
                    "binary_sha256": hash,
                    "bin_dir": bin,
                    "cli_sha256": cli_sha,
                    "team": team,
                    "public": public
                });
                if bundle_version != release_version {
                    record["bundle_version"] = json!(bundle_version);
                }
                platform::register(&exe, &self.prior, &mut record, |record| {
                    write(&self.receipt, record).context("receipt write failed")
                })
            })();

            if let Err(e) = result {
                if cli_written {
                    if let Some(bytes) = prior_cli_bytes {
                        let _ = fs::write(&self.cli, bytes);
                    } else {
                        let _ = fs::remove_file(&self.cli);
                    }
                }
                let move_failed = fs::rename(&self.app, &staged);
                let restore = if replacing {
                    move_failed.and_then(|()| fs::rename(&backup, &self.app))
                } else {
                    move_failed
                };
                if let Err(restore_err) = restore {
                    let saved = stage.keep();
                    return Err(e.context(format!(
                        "rollback failed ({restore_err}); recovery directory {}",
                        saved.display()
                    )));
                }
                return Err(e);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_lock_acquires_blocks_second_handle_and_reacquires_after_drop() {
        let dir = tempfile::tempdir().expect("temp dir");
        let lock_path = dir.path().join(".cadio-install.lock");
        let open_lock = || {
            let mut opts = File::options();
            opts.read(true).write(true).create(true);
            #[cfg(unix)]
            opts.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
            opts.open(&lock_path).expect("open lock file")
        };

        let first = open_lock();
        first.try_lock().expect("first lock acquisition");

        let second = open_lock();
        assert!(
            second.try_lock().is_err(),
            "concurrent lock attempt must fail while first lock is held"
        );
        drop(second);
        drop(first);

        let third = open_lock();
        third.try_lock().expect("re-acquire lock after drop");
    }
}
