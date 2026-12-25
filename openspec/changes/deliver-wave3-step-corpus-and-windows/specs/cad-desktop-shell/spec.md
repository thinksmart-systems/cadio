## ADDED Requirements

### Requirement: Windows native desktop host runs Cadio on nsh-platform-windows with full lifecycle and Windows-safe test parity

`cadio-app` SHALL wire `nsh-platform-windows = "=0.10.1"` under `[target.'cfg(target_os = "windows")'.dependencies]` and implement `shell_nsh/windows.rs` with full window lifecycle, dark-mode sync, recovery, UTF-8 path open, and `--new-instance` support. Unix-only symlink test helpers SHALL gate under `#[cfg(unix)]` alongside native Windows security tests.

#### Scenario: Windows production build compiles cleanly and matches the verified NSH dependency graph

- **WHEN** `windows-latest` CI runs `cargo tree --locked --offline -p cadio-app --no-default-features --features nsh` and builds `cadio-app` + workspace test suites
- **THEN** the dependency graph contains `nsh-core v0.10.1` and `nsh-platform-windows v0.10.1`, contains zero `gpui` entries, matches default and `--all-features` graphs, and all core crate unit tests plus `cadio-app` unit and agent IPC tests compile and pass

#### Scenario: Unix symlink tests remain active on Unix while Windows exercises native path confinement

- **WHEN** `cargo test --offline --locked -p cadio-app --test agent` runs on both Unix (`ubuntu-24.04` / `macos-latest`) and Windows (`windows-latest`)
- **THEN** Unix continues running all `std::os::unix::fs::symlink` escape tests, and Windows passes native loopback IPC, token authentication, `..` traversal, and outside-root path confinement tests with zero skipped security contracts

### Requirement: Windows native distribution follows native-distribution v1 with zero end-user interpreter dependencies

`scripts/package-windows.py`, `tools/cadio-installer/src/windows.rs`, and `scripts/install.ps1` SHALL package, install, update, and roll back `x86_64-pc-windows-msvc` `.zip` releases with SHA-256 `checksums.txt` and `schema_version: 1` `latest.json`/`beta.json` per `docs/native-distribution.md` v1. End-user machines SHALL NEVER probe Python, Node.js, jq, Cargo, or package managers.

#### Scenario: Windows package and disposable-home install/upgrade/rollback succeed under interpreter traps

- **WHEN** `scripts/tests/test_windows_installer.py` builds a Windows bundle via `scripts/package-windows.py`, prepends failing trap shims (`python.cmd`, `python3.cmd`, `node.cmd`, `jq.cmd`, `cargo.cmd`) onto `PATH` in a disposable `USERPROFILE`/`LOCALAPPDATA`, and runs `scripts/install.ps1` for fresh install, upgrade, channel switch (`stable` -> `beta`), and injected-failure rollback
- **THEN** fresh install places `cadio.exe` and `cadio-installer.exe` with `cadio.exe --version` matching the release manifest, zero interpreter traps fire, user documents remain untouched, a corrupted archive SHA-256 is refused before activation, and an injected upgrade failure rolls back cleanly leaving the prior version runnable

#### Scenario: windows-latest CI qualifies native desktop build, agent IPC, and Windows installer contract

- **WHEN** a pull request or release workflow executes the `windows-latest` CI job in `.github/workflows/`
- **THEN** CI verifies the `nsh-platform-windows = "=0.10.1"` production graph, runs workspace/app tests including Windows local IPC, packages the `x86_64-pc-windows-msvc` zip + `latest.json` + `checksums.txt`, and passes the disposable-home `install.ps1` verification test
