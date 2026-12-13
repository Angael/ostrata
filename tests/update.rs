#![cfg(unix)]
use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn update_replaces_only_after_verification_and_throttles_background_checks() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("ostrata");
    fs::copy(env!("CARGO_BIN_EXE_ostrata"), &exe).unwrap();
    let curl = dir.path().join("curl");
    fs::write(
        &curl,
        r#"#!/bin/sh
set -eu
while [ "$1" != -o ]; do shift; done
case "$3" in
  https://api.github.com/repos/Angael/ostrata/releases/latest) echo "$RELEASE" > "$2" ;;
  "https://github.com/Angael/ostrata/releases/download/v99.0.0/$ASSET") printf replacement > "$2" ;;
  *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(curl, fs::Permissions::from_mode(0o755)).unwrap();
    let edition = if cfg!(feature = "desktop") {
        "desktop"
    } else {
        "cli"
    };
    let asset = format!(
        "ostrata-{edition}-{}-{}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let release = |bytes: &[u8]| {
        serde_json::json!({
            "tag_name":"v99.0.0",
            "assets":[{"name":asset,"digest":format!("sha256:{:x}",Sha256::digest(bytes))}]
        })
        .to_string()
    };
    let command = |bytes: &[u8]| {
        let mut cmd = Command::new(&exe);
        cmd.arg("update")
            .env("PATH", dir.path())
            .env("ASSET", &asset)
            .env("RELEASE", release(bytes));
        cmd
    };
    let failed = command(b"wrong").output().unwrap();
    assert!(String::from_utf8_lossy(&failed.stderr).contains("checksum mismatch"));
    assert!(
        command(b"replacement")
            .arg("--background")
            .status()
            .unwrap()
            .success()
    );
    assert!(command(b"replacement").status().unwrap().success());
    assert_eq!(fs::read(&exe).unwrap(), b"replacement");
    assert_ne!(exe.metadata().unwrap().permissions().mode() & 0o111, 0);
}
