//! Exercise the product's Unix listener and native workbench on the NSH engine thread.
use crate::native::Mounted;
use cadio_app::{agent, shell_nsh::state::Workbench};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(super) fn mounted(dir: &Path) -> Mounted {
    Mounted::new(Workbench::new().with_agent_directory(dir))
}

pub(super) fn listen(ui: &mut Mounted, dir: &Path) -> (PathBuf, String) {
    ui.call("agent.listen", json!({})).unwrap();
    let socket = dir.join("agent.sock");
    assert!(agent::channel::listening(&socket), "listener at {socket:?}");
    let token = std::fs::read_to_string(dir.join("agent.token"))
        .unwrap()
        .trim()
        .to_owned();
    (socket, token)
}

/// Poll native component tasks while a separate socket client waits for the UI thread.
pub(super) fn client<T: Send + 'static>(
    ui: &mut Mounted,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    let worker = std::thread::spawn(work);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !worker.is_finished() {
        assert!(
            Instant::now() < deadline,
            "native workbench did not answer the client"
        );
        ui.frame();
        std::thread::sleep(Duration::from_millis(2));
    }
    ui.frame();
    worker.join().expect("socket client thread")
}

/// macOS sockaddr_un paths are byte-limited. Never place sockets under the long per-user TMPDIR.
pub(super) struct TempDirGuard(pub(super) PathBuf);
impl TempDirGuard {
    pub(super) fn new(name: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        use std::sync::atomic::Ordering;
        loop {
            let base = if cfg!(unix) {
                PathBuf::from("/tmp")
            } else {
                std::env::temp_dir()
            };
            let path = base.join(format!(
                "cadio-window-{name}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("isolated socket directory: {e}"),
            }
        }
    }
    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
