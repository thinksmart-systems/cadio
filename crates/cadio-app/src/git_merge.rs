//! Git passes three temporary files and the real path of the document.
//! Only the temporary current-side file may be replaced by the driver.
use crate::session::{
    ParamCheck, Registry, builtin,
    program::{ReplayLocation, replay_editable},
};
use cadio_model::{
    Document,
    merge::{Conflict, merge},
};
use std::{fs, io::Write, path::Path, process::ExitCode};

pub fn run(args: &[String]) -> ExitCode {
    let [base, ours, theirs, path] = args else {
        eprintln!("usage: cadio merge-driver <base> <ours> <theirs> <document-path>");
        return ExitCode::from(2);
    };
    match reconcile(base, ours, theirs, path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(conflict) => {
            eprintln!(
                "{}",
                serde_json::json!({"document":path,"conflict":conflict})
            );
            ExitCode::FAILURE
        }
    }
}

fn failure(target: &str, error: impl std::fmt::Display) -> Conflict {
    Conflict {
        target: target.to_owned(),
        reason: error.to_string(),
    }
}

fn read(path: &str, side: &str) -> Result<Document, Conflict> {
    let text = fs::read_to_string(path).map_err(|e| failure(side, e))?;
    Document::parse(&text).map_err(|e| failure(side, e))
}

fn reconcile(base: &str, ours: &str, theirs: &str, path: &str) -> Result<(), Conflict> {
    let result = merge(
        &read(base, "base")?,
        &read(ours, "ours")?,
        &read(theirs, "theirs")?,
    )?;
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut candidate = result.clone();
    // Check exactly what can be opened: the saved selection and every other named row.
    // Unconfigured dimensions can be placeholders when all variants override them.
    let selected = result.active_configuration.as_ref();
    let others = result
        .configurations
        .keys()
        .map(Some)
        .filter(|row| *row != selected);
    for row in std::iter::once(selected).chain(others) {
        candidate.active_configuration = row.cloned();
        replay_editable(&registry, &candidate, ReplayLocation::file(path).reviewed())
            .map_err(|e| failure(row.map_or("base model", String::as_str), e))?;
    }
    replace(Path::new(ours), &result.to_text()).map_err(|e| failure("ours", e))
}

fn replace(destination: &Path, text: &str) -> std::io::Result<()> {
    let tmp = destination.with_extension(format!("cadio-merge-{}", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|_| fs::rename(&tmp, destination));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
