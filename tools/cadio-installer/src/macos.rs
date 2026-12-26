use super::*;
pub const APP: &str = "Cadio.app";
pub const EXE: &str = "Contents/MacOS/cadio";
pub const TRIPLE: &str = "apple-darwin";
const ID: &str = "systems.thinksmart.cadio";

pub fn default_dir(_: &Path) -> PathBuf {
    "/Applications".into()
}
pub fn cache(home: &Path) -> PathBuf {
    home.join("Library/Caches/Cadio")
}
pub fn identity(bundle: &Path) -> Result<BundleIdentity> {
    let plist = plist::Value::from_file(bundle.join("Contents/Info.plist"))?;
    let dict = plist.as_dictionary().context("invalid Info.plist")?;
    let field = |k: &str| dict.get(k).and_then(plist::Value::as_string);
    ensure!(
        field("CFBundleIdentifier") == Some(ID)
            && field("CFBundleExecutable") == Some("cadio")
            && field("CFBundlePackageType") == Some("APPL"),
        "invalid Cadio.app identity"
    );
    let base = field("CFBundleShortVersionString").context("missing version")?;
    let v = field("CadioReleaseVersion").unwrap_or(base);
    ensure!(
        v.split('-').next() == Some(base),
        "inconsistent bundle version"
    );
    let commit = field("CadioBuildCommit")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Ok(BundleIdentity {
        version: v.to_owned(),
        commit,
    })
}
pub fn signature(bundle: &Path) -> Result<Option<String>> {
    run(Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(bundle))?;
    let signature = Command::new("/usr/bin/codesign")
        .args(["-dv", "--verbose=4"])
        .arg(bundle)
        .output()?;
    let details = String::from_utf8(signature.stderr)?;
    ensure!(
        signature.status.success() && details.lines().any(|l| l == format!("Identifier={ID}")),
        "incorrect signing identity"
    );
    let team = details
        .lines()
        .find_map(|l| l.strip_prefix("TeamIdentifier="))
        .context("missing team")?;
    ensure!(
        team.len() == 10
            && team
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()),
        "invalid team"
    );
    run(Command::new("/usr/sbin/spctl")
        .args(["--assess", "--type", "execute"])
        .arg(bundle))?;
    Ok(Some(team.to_owned()))
}
pub fn unpack(archive: &Path, dest: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
    ensure!(!zip.is_empty(), "empty release archive");
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index)?;
        let p = Path::new(entry.name());
        let valid = p.starts_with(APP)
            || p == Path::new("__MACOSX")
            || p.starts_with("__MACOSX/Cadio.app")
            || p == Path::new("__MACOSX/._Cadio.app");
        ensure!(
            valid
                && !entry.name().contains(['\\', '\0'])
                && !p.components().any(|c| c == std::path::Component::ParentDir)
                && matches!(
                    entry.unix_mode().unwrap_or(0) & 0o170000,
                    0 | 0o040000 | 0o100000
                ),
            "unexpected archive entry"
        );
    }
    run(Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(archive)
        .arg(dest))
}
pub fn copy(source: &Path, dest: &Path) -> Result<()> {
    run(Command::new("/usr/bin/ditto").arg(source).arg(dest))
}
pub fn register(
    _: &Path,
    _: &Value,
    record: &mut Value,
    finish: impl FnOnce(&Value) -> Result<()>,
) -> Result<()> {
    finish(record)
}
