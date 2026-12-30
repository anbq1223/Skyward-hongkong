//! Only the active slot's ramdisk describes the installed framework.
//! /data/adb may still contain tools from a previous installation.
use super::{Framework, RootTool};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use skyward_bootimg::{BootImage, Ramdisk};
use skyward_vab::Slot;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};

pub const SIZE: usize = 8 << 20;
const STOCK: &str = "95df8dd77bf9591549fcac7cf21322dd566d6670c8a64cd3ea47598b6c11e7dc";

pub fn is_stock(bytes: &[u8]) -> bool {
    format!("{:x}", Sha256::digest(bytes)) == STOCK
}

pub fn read_init_boot(slot: Slot) -> Result<(PathBuf, Vec<u8>)> {
    let by_name = Path::new(skyward_block::BY_NAME);
    let path = by_name.join(format!("init_boot{}", slot.suffix()));
    ensure!(fs::metadata(&path)?.file_type().is_block_device(), "not an init_boot block device");
    ensure!(skyward_block::size_bytes(&path)? == SIZE as u64, "unexpected init_boot size");
    let mut before = vec![0; SIZE];
    File::open(&path)?.read_exact(&mut before)?;
    Ok((path, before))
}

pub fn current() -> Result<Framework> {
    let slot = skyward_vab::current_slot()?.context("unknown slot")?;
    let (_, bytes) = read_init_boot(slot)?;
    identify_image(&bytes)
}

pub fn identify_image(bytes: &[u8]) -> Result<Framework> {
    if is_stock(bytes) {
        return Ok(Framework::Stock);
    }
    let ramdisk = Ramdisk::decode(&BootImage::parse(bytes)?.ramdisk)?;
    let magisk = ramdisk.find(".backup/.magisk").is_some() && ramdisk.find("overlay.d/sbin/magisk.xz").is_some();
    let lkm = ramdisk.find("kernelsu.ko");
    Ok(match (magisk, lkm) {
        (true, None) => Framework::Installed(RootTool::Magisk),
        (false, Some(ko)) => lkm_tool(&ko.data).map_or(Framework::Unknown, Framework::Installed),
        _ => Framework::Unknown,
    })
}

pub fn lkm_tool(bytes: &[u8]) -> Option<RootTool> {
    if !bytes.starts_with(b"\x7fELF\x02\x01") || bytes.get(16..20)? != [1, 0, 183, 0] {
        return None;
    }
    let has = |tag: &[u8]| bytes.windows(tag.len()).any(|w| w == tag);
    if has(b"com.sukisu.nova") || has(b"sukisu_") {
        Some(RootTool::SukiSu)
    } else if has(b"me.weishu.kernelsu") {
        Some(RootTool::KernelSu)
    } else {
        None
    }
}
