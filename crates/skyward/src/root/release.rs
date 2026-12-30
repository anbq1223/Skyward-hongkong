//! Official stable releases only. Recheck the chosen tag before downloading.
use super::*;
use serde_json::Value;
use skyward_net::http;
use std::time::Duration;

struct Asset {
    url: String,
    size: u64,
    digest: String,
}

pub(super) struct Release {
    pub tag: String,
    daemon: Asset,
    module: Asset,
    manager: Asset,
}

fn get(agent: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>> {
    let mut response = agent.get(url)
        .header("User-Agent", concat!("Skyward/", env!("CARGO_PKG_VERSION")))
        .config().https_only(true).timeout_global(Some(Duration::from_secs(120))).build()
        .call().context("GitHub request failed")?;
    ensure!(response.status().is_success(), "GitHub HTTP {}", response.status());
    Ok(response.body_mut().with_config().limit(limit).read_to_vec()?)
}

impl Asset {
    fn read(value: &Value, base: &str, limit: u64) -> Result<Self> {
        let name = value["name"].as_str().context("missing name")?;
        ensure!(name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)), "invalid asset name");
        let url = format!("{base}/{name}");
        ensure!(value["browser_download_url"].as_str() == Some(&url), "unexpected asset URL");
        let size = value["size"].as_u64().context("missing size")?;
        ensure!((1..=limit).contains(&size), "invalid size: {name}");
        let digest = value["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).context("missing release SHA-256")?;
        ensure!(digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()), "invalid SHA-256");
        Ok(Self { url, size, digest: digest.to_owned() })
    }

    fn fetch(&self, agent: &ureq::Agent) -> Result<Vec<u8>> {
        let bytes = get(agent, &self.url, self.size + 1)?;
        ensure!(bytes.len() as u64 == self.size && hex::encode(Sha256::digest(&bytes)) == self.digest,
            "SHA-256 mismatch: {}", self.url);
        Ok(bytes)
    }
}

fn repo(tool: RootTool) -> Result<&'static str> {
    match tool {
        RootTool::KernelSu => Ok("tiann/KernelSU"),
        RootTool::SukiSu => Ok("SukiSU-Nova/SukiSU-Nova"),
        RootTool::Magisk => bail!("Magisk uses the bundled release"),
    }
}

fn parse(tool: RootTool, bytes: &[u8]) -> Result<Release> {
    let release: Value = serde_json::from_slice(bytes)?;
    ensure!(release["draft"] == false && release["prerelease"] == false, "expected a stable release");
    let tag = release["tag_name"].as_str().context("missing release tag")?;
    ensure!(tag.starts_with('v') && (2..=40).contains(&tag.len()) &&
        tag[1..].bytes().all(|c| c.is_ascii_digit() || c == b'.'), "unsupported release tag");
    let base = format!("https://github.com/{}/releases/download/{tag}", repo(tool)?);
    let assets = release["assets"].as_array().context("missing release assets")?;
    let find = |name: &str, limit| {
        let value = assets.iter().find(|a| a["name"].as_str() == Some(name))
            .with_context(|| format!("missing {name}"))?;
        Asset::read(value, &base, limit)
    };
    let (prefix, suffix) = match tool {
        RootTool::SukiSu => ("SukiSU_Nova_", "-arm64-v8a-release.apk"),
        _ => ("KernelSU_", "-release.apk"),
    };
    let prefix = format!("{prefix}{tag}_");
    let manager = assets.iter().find(|a| {
        a["name"].as_str().and_then(|s| s.strip_prefix(&prefix)).and_then(|s| s.strip_suffix(suffix))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
    }).context("missing official ARM64 manager APK")?;
    Ok(Release {
        tag: tag.to_owned(),
        daemon: find("ksud-aarch64-linux-android", 24 << 20)?,
        module: find(&format!("lkm-aarch64-{HONGKONG_KMI}_kernelsu.ko"), MAX_KO)?,
        manager: Asset::read(manager, &base, 48 << 20)?,
    })
}

pub(super) fn latest(tool: RootTool, servers: Servers) -> Result<(ureq::Agent, Release)> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", repo(tool)?);
    let agent = http::agent(servers);
    let release = parse(tool, &get(&agent, &url, 2 << 20)?)?;
    Ok((agent, release))
}

pub(super) fn download(tool: RootTool, tag: &str, servers: Servers) -> Result<Payload> {
    let (agent, release) = latest(tool, servers)?;
    ensure!(release.tag == tag, "版本已变化，请重新检查 / Release changed");
    Ok(Payload {
        tag: release.tag,
        daemon: Some(release.daemon.fetch(&agent)?),
        module: Some(release.module.fetch(&agent)?),
        manager: release.manager.fetch(&agent)?,
    })
}
