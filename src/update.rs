//! Signed release metadata with fixed GitHub asset names. The UI never supplies
//! a URL, a filesystem target or executable bytes.
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{digest, signature};
use semver::Version;
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path, time::Duration};

const RELEASES: &str = "https://github.com/Lumice/Quay/releases";
const PUBLIC_KEY: &str = include_str!("../packaging/update.pub");
const MAX_SIZE: usize = 128 * 1024 * 1024;
#[cfg(windows)]
const ASSET: &str = "Quay-Setup-x64.exe";
#[cfg(not(windows))]
const ASSET: &str = "quay-linux-x64";

#[derive(Deserialize)]
struct Envelope {
    signed: String,
    signature: String,
}
#[derive(Deserialize)]
struct Release {
    version: String,
    artifacts: BTreeMap<String, String>,
}

fn key() -> Result<Vec<u8>> {
    let der = STANDARD.decode(
        PUBLIC_KEY
            .lines()
            .filter(|l| !l.starts_with("---"))
            .collect::<String>(),
    )?;
    ensure!(
        der.len() == 44 && hex::encode(&der[..12]) == "302a300506032b6570032100",
        "Invalid release public key"
    );
    Ok(der[12..].to_vec())
}

fn verified(data: &[u8], public: &[u8]) -> Result<Release> {
    let envelope: Envelope = serde_json::from_slice(data)?;
    let message = STANDARD.decode(envelope.signed)?;
    let sig = STANDARD.decode(envelope.signature)?;
    signature::UnparsedPublicKey::new(&signature::ED25519, public)
        .verify(&message, &sig)
        .map_err(|_| anyhow::anyhow!("Invalid Quay release signature"))?;
    let release: Release = serde_json::from_slice(&message)?;
    let v = Version::parse(&release.version)?;
    ensure!(
        v.pre.is_empty() && v.build.is_empty(),
        "Expected a stable version"
    );
    let hash = release
        .artifacts
        .get(ASSET)
        .context("Release is missing the current platform")?;
    ensure!(hex::decode(hash)?.len() == 32, "Invalid release checksum");
    Ok(release)
}
fn check_bytes(release: &Release, bytes: &[u8]) -> Result<()> {
    let hash = hex::encode(digest::digest(&digest::SHA256, bytes));
    ensure!(
        !bytes.is_empty() && release.artifacts.get(ASSET) == Some(&hash),
        "Downloaded update failed verification"
    );
    Ok(())
}
async fn fetch(url: String, max: usize) -> Result<Vec<u8>> {
    let mut response = reqwest::Client::builder()
        .user_agent(concat!("Quay/", env!("CARGO_PKG_VERSION"), " (desktop)"))
        .https_only(true)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(if max == MAX_SIZE { 180 } else { 20 }))
        .build()?
        .get(url)
        .send()
        .await?
        .error_for_status()?;
    let mut data = Vec::new();
    while let Some(b) = response.chunk().await? {
        ensure!(data.len() + b.len() <= max, "Oversized update response");
        data.extend_from_slice(&b);
    }
    Ok(data)
}
async fn latest() -> Result<Option<Release>> {
    let data = fetch(format!("{RELEASES}/latest/download/latest.json"), 65536).await?;
    let release = verified(&data, &key()?)?;
    Ok(
        (Version::parse(&release.version)? > Version::parse(env!("CARGO_PKG_VERSION"))?)
            .then_some(release),
    )
}
pub async fn check() -> Result<Option<String>> {
    Ok(latest().await?.map(|release| release.version))
}
fn asset_url(version: &str, asset: &str) -> String {
    format!("{RELEASES}/download/v{version}/{asset}")
}
pub async fn install(expected: String) -> Result<()> {
    let r = latest().await?.context("No newer release available")?;
    ensure!(
        r.version == expected,
        "Release changed. Check for updates again."
    );
    let bytes = fetch(asset_url(&r.version, ASSET), MAX_SIZE).await?;
    tokio::task::spawn_blocking(move || {
        check_bytes(&r, &bytes)?;
        let executable = std::env::current_exe()?;
        replace(&executable, &bytes)
    })
    .await?
}
#[cfg(not(windows))]
fn replace(exe: &Path, bytes: &[u8]) -> Result<()> {
    use std::{io::Write, os::unix::fs::PermissionsExt};
    ensure!(
        cfg!(target_os = "linux") && cfg!(target_arch = "x86_64"),
        "Unsupported platform"
    );
    ensure!(
        exe.file_name().is_some_and(|s| s == "quay"),
        "Only packaged Quay binaries support in-place updates"
    );
    let mut file =
        tempfile::NamedTempFile::new_in(exe.parent().context("Missing install folder")?)?;
    file.write_all(bytes)?;
    file.as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o755))?;
    file.as_file().sync_all()?;
    file.persist(exe)?;
    Ok(())
}
#[cfg(windows)]
fn replace(exe: &Path, bytes: &[u8]) -> Result<()> {
    use std::{io::Write, process::Command};
    ensure!(cfg!(target_arch = "x86_64"), "Unsupported platform");
    let dir = exe.parent().context("Missing install folder")?;
    let staging = dir.join(".quay-update");
    std::fs::create_dir_all(&staging)?;
    let mut setup = tempfile::NamedTempFile::new_in(&staging)?;
    setup.write_all(bytes)?;
    setup.as_file().sync_all()?;
    let path = staging.join("setup.exe");
    drop(setup.persist(&path)?);
    if let Err(e) = Command::new(&path).current_dir(&staging).spawn() {
        let _ = std::fs::remove_file(path);
        return Err(e.into());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    #[test]
    fn versioned_github_asset_urls() {
        for asset in ["quay-linux-x64", "Quay-Setup-x64.exe"] {
            assert_eq!(
                asset_url("0.2.0", asset),
                format!("https://github.com/Lumice/Quay/releases/download/v0.2.0/{asset}")
            );
        }
    }
    #[test]
    fn release_requires_signed_metadata_and_matching_asset() {
        let keys = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(keys.as_ref()).unwrap();
        let raw = b"test payload";
        let hash = hex::encode(digest::digest(&digest::SHA256, raw));
        let body =
            serde_json::to_vec(&serde_json::json!({"version":"1.0.0","artifacts":{(ASSET):hash}}))
                .unwrap();
        let sig = kp.sign(&body);
        let wrap = |data: &[u8]| {
            serde_json::to_vec(&serde_json::json!({"signed":STANDARD.encode(data),"signature":STANDARD.encode(sig.as_ref())})).unwrap()
        };
        let r = verified(&wrap(&body), kp.public_key().as_ref()).unwrap();
        assert!(verified(&wrap(&body), &key().unwrap()).is_err());
        assert!(verified(&wrap(b"tamper"), kp.public_key().as_ref()).is_err());
        check_bytes(&r, raw).unwrap();
        assert!(check_bytes(&r, b"changed").is_err());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn replaces_only_packaged_executable() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("quay");
        std::fs::write(&exe, b"old").unwrap();
        replace(&exe, b"new").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert!(replace(&dir.path().join("workbench"), b"new").is_err());
    }
}
