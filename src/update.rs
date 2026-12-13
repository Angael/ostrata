use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

const API: &str = "https://api.github.com/repos/Angael/ostrata/releases/latest";
const INTERVAL: Duration = Duration::from_secs(6 * 3600);

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
}

fn asset_name() -> String {
    let edition = if cfg!(feature = "desktop") {
        "desktop"
    } else {
        "cli"
    };
    format!(
        "ostrata-{edition}-{}-{}{}",
        env::consts::OS,
        env::consts::ARCH,
        env::consts::EXE_SUFFIX
    )
}

fn due(path: &Path) -> bool {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_none_or(|age| age >= INTERVAL)
}

pub fn start(ui: bool) {
    if cfg!(debug_assertions) || env::var_os("OSTRATA_NO_UPDATE").is_some() {
        return;
    }
    let Ok(exe) = env::current_exe() else { return };
    let check = move || {
        if due(&exe.with_extension("update-check")) {
            let mut child = Command::new(&exe);
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut child, 0x08000000);
            if let Ok(mut process) = child
                .args(["update", "--background"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                std::thread::spawn(move || {
                    let _ = process.wait();
                });
            }
        }
    };
    check();
    if ui {
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(3600));
                check();
            }
        });
    }
}

fn download(url: &str, path: &Path) -> Result<()> {
    let mut curl = Command::new("curl");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut curl, 0x08000000);
    let status = curl
        .args([
            "-q",
            "-fsSL",
            "--proto",
            "=https",
            "--max-time",
            "180",
            "-o",
        ])
        .arg(path)
        .arg(url)
        .status()
        .context("Run curl to download update")?;
    ensure!(status.success(), "Download failed for {url}");
    Ok(())
}

fn newer(tag: &str, current: &str) -> Result<bool> {
    let version = Version::parse(
        tag.strip_prefix('v')
            .context("Expected v-prefixed release")?,
    )?;
    ensure!(
        version.pre.is_empty() && version.build.is_empty(),
        "Expected stable version"
    );
    Ok(version > Version::parse(current)?)
}

fn verify(path: &Path, digest: &str) -> Result<()> {
    let mut hash = Sha256::new();
    std::io::copy(&mut fs::File::open(path)?, &mut hash)?;
    ensure!(
        format!("sha256:{:x}", hash.finalize()) == digest,
        "Release checksum mismatch"
    );
    Ok(())
}

pub fn run(background: bool) -> Result<()> {
    let marker = env::current_exe()?.with_extension("update-check");
    let file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&marker)?;
    fs2::FileExt::try_lock_exclusive(&file).context("Update check already running")?;
    if background && !due(&marker) && file.metadata()?.len() > 0 {
        return Ok(());
    }
    file.set_len(1)?;
    file.set_modified(std::time::SystemTime::now())?;
    let dir = tempfile::tempdir()?;
    let metadata = dir.path().join("release.json");
    download(API, &metadata)?;
    let release: Release = serde_json::from_slice(&fs::read(metadata)?)?;
    let tag = release.tag_name;
    if !newer(&tag, env!("CARGO_PKG_VERSION"))? {
        println!("Ostrata is up to date.");
        return Ok(());
    }
    let name = asset_name();
    let digest = release
        .assets
        .iter()
        .find(|a| a.name == name)
        .and_then(|a| a.digest.as_deref())
        .with_context(|| format!("Missing asset or checksum for {name}"))?;
    let binary = dir.path().join(&name);
    download(
        &format!("https://github.com/Angael/ostrata/releases/download/{tag}/{name}"),
        &binary,
    )?;
    verify(&binary, digest)?;
    self_replace::self_replace(binary)?;
    println!("Installed Ostrata {tag}. Restart Ostrata to use it.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_upgrades_only() {
        assert!(newer("v0.10.0", "0.9.0").unwrap());
        assert!(!newer("v0.2.0", "0.2.0").unwrap());
        assert!(!newer("v0.1.0", "0.2.0").unwrap());
        assert!(newer("v1.0.0-beta", "0.2.0").is_err());
    }
    #[test]
    fn rejects_corruption() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let digest = format!("sha256:{:x}", Sha256::digest(b""));
        verify(file.path(), &digest).unwrap();
        fs::write(file.path(), "changed").unwrap();
        assert!(verify(file.path(), &digest).is_err());
    }
}
