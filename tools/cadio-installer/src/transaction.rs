use super::*;
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::io::Write;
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
        let lock = File::options()
            .append(true)
            .create(true)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
            .open(self.app.with_file_name(".cadio-install.lock"))?;
        lock.try_lock().context("another installer is running")?;
        self.verify()?;
        Ok(lock)
    }

    pub(super) fn commit(
        &self,
        source: &Path,
        v: &str,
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
        ensure!(actual == v && digest == hash, "staged executable differs");
        if public {
            ensure!(
                platform::signature(&staged)? == team,
                "staged signature differs"
            );
        }
        self.verify()?;
        let replacing = !self.prior.is_null();
        swap(&staged, &self.app, replacing)?;
        let exe = self.app.join(platform::EXE);
        let mut linked = false;
        let result = (|| -> Result<()> {
            if !self.cli.is_symlink() {
                symlink(&exe, &self.cli)?;
                linked = true;
            }
            let mut record = json!({"product":"cadio","version":v,"channel":self.channel,"installed_channel":self.channel,
                "binary_sha256":hash,"bin_dir":bin,"team":team,"public":public});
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
}
