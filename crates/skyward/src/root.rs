//! User-confirmed, current-slot installation on hongkong. The upstream
//! patchers only receive a private regular file, never a partition path.
mod release;
mod transaction;

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use skyward_bootimg::{BootImage, Ramdisk};
use skyward_sys::worker::Worker;
use skyward_ui::app::{Framework, HONGKONG_KMI, RootSource, RootTask, RootTool};
use skyward_net::http::Servers;
use skyward_vab::{Slot, Standing};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

// NewPartitionInfo from Xiaomi's OS4.0.37.0.XFRCNXM full OTA.
use skyward_install::module::{self, SIZE};
const BOOT: &str = "80a7cb4055ca9c30fb8cf594052cc344353587dc1c2a5fa5b479a1a90159be85";
const ASSETS: &str = "/skyward";
const MAX_KO: u64 = 8 << 20;

pub type Installer = Worker<Result<String, String>>;

pub fn start(tool: RootTool, slot: Slot, task: RootTask, servers: Servers) -> Result<Installer> {
    Worker::start("manual-root", move |events| {
        let result = run(tool, slot, task, servers).map_err(|e| format!("{e:#}"));
        events.tell(result);
    })
}

fn check_slot(slot: Slot) -> Result<()> {
    let unlocked = skyward_block::boot_param("androidboot.vbmeta.device_state")?;
    ensure!(
        unlocked.as_deref() == Some("unlocked"),
        "Bootloader 未确认解锁 / Unlock status unknown or locked"
    );
    ensure!(
        skyward_vab::current_slot()? == Some(slot),
        "当前槽位不符 / Slot changed"
    );
    ensure!(
        skyward_vab::boot::next_slot()? == slot,
        "待切换槽位 / Slot switch pending"
    );
    ensure!(
        skyward_vab::standing(slot)? == Standing::None,
        "系统更新状态异常或尚未完成 / Check OTA status"
    );
    Ok(())
}

fn target(slot: Slot) -> Result<(PathBuf, Vec<u8>)> {
    let (path, before) = module::read_init_boot(slot)?;
    let by_name = Path::new(skyward_block::BY_NAME);
    let boot = by_name.join(format!("boot{}", slot.suffix()));
    ensure!(skyward_block::size_bytes(&boot)? == 96 << 20, "unexpected boot size");
    let mut digest = Sha256::new();
    io::copy(&mut File::open(boot)?.take(96 << 20), &mut digest)?;
    ensure!(
        hex::encode(digest.finalize()) == BOOT,
        "boot 版本不符 / Stock boot required"
    );
    Ok((path, before))
}

fn exports() -> Result<PathBuf> {
    let mut dir = PathBuf::from(skyward_crypto::data::SDCARD);
    for name in ["Download", "Skyward"] {
        dir.push(name);
        match fs::create_dir(&dir) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                ensure!(dir.symlink_metadata()?.is_dir(), "unsafe export folder");
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(dir)
}

fn regular_file(path: &Path, max: u64) -> Result<Vec<u8>> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    let meta = file.metadata()?;
    ensure!(meta.is_file() && meta.len() <= max, "invalid file or size: {}", path.display());
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == meta.len(), "file changed");
    Ok(bytes)
}

fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("missing export directory")?;
    if !path.try_exists()? {
        let mut out = tempfile::NamedTempFile::new_in(dir)?;
        out.write_all(bytes)?;
        out.as_file().sync_all()?;
        out.persist_noclobber(path)?;
        File::open(dir)?.sync_all()?;
    }
    ensure!(regular_file(path, bytes.len() as u64)? == bytes, "文件校验失败 / File mismatch: {}", path.display());
    Ok(())
}

fn original(slot: Slot, current: &[u8]) -> Result<(PathBuf, Vec<u8>)> {
    let path = exports()?.join(format!("init_boot{}.OS4.0.37.0.XFRCNXM.img", slot.suffix()));
    if module::is_stock(current) {
        save(&path, current)?;
    }
    let bytes = regular_file(&path, SIZE as u64).context("需要当前槽位的原厂备份 / Missing stock backup")?;
    ensure!(module::is_stock(&bytes), "原厂备份校验失败 / Invalid stock backup");
    Ok((path, bytes))
}

struct Payload {
    tag: String,
    daemon: Option<Vec<u8>>,
    module: Option<Vec<u8>>,
    manager: Vec<u8>,
}

fn bundled(tool: RootTool, local: Option<&str>) -> Result<Payload> {
    let (apk, lib, ko) = match tool {
        RootTool::KernelSu => ("KernelSU.apk", "libksud.so", "kernelsu.ko"),
        RootTool::SukiSu => ("SukiSU-Nova.apk", "liblaapkjdiji.so", "sukisu.ko"),
        RootTool::Magisk => ("Magisk.apk", "", ""),
    };
    let manager = fs::read(Path::new(ASSETS).join(apk))?;
    let tag = tool.version().split_whitespace().next().unwrap_or_default().to_string();
    if tool == RootTool::Magisk {
        ensure!(local.is_none(), "Magisk uses no LKM");
        return Ok(Payload { tag, manager, daemon: None, module: None });
    }
    let mut daemon = Vec::new();
    zip::ZipArchive::new(io::Cursor::new(&manager))?
        .by_name(&format!("lib/arm64-v8a/{lib}"))?
        .read_to_end(&mut daemon)?;
    let module = match local {
        Some(path) => {
            let path = Path::new(path);
            ensure!(path.starts_with("/sdcard") || path.starts_with("/mnt/usb"), "invalid module location");
            ensure!(path.components().all(|c| !matches!(c, std::path::Component::ParentDir)), "invalid path");
            regular_file(path, MAX_KO)?
        }
        None => fs::read(Path::new(ASSETS).join(ko))?,
    };
    Ok(Payload { tag, manager, daemon: Some(daemon), module: Some(module) })
}

fn export_manager(tool: RootTool, payload: &Payload) -> Result<PathBuf> {
    let name = tool.name().replace(' ', "-");
    let path = exports()?.join(format!("{name}-{}.apk", payload.tag));
    zip::ZipArchive::new(io::Cursor::new(&payload.manager))?.by_name("AndroidManifest.xml")?;
    save(&path, &payload.manager)?;
    Ok(path)
}

fn patch_lkm(work: &Path, tool: RootTool, payload: &Payload) -> Result<PathBuf> {
    let daemon = payload.daemon.as_deref().context("missing ksud")?;
    ensure!(daemon.starts_with(b"\x7fELF\x02\x01") && daemon.get(18..20) == Some(&[183, 0]), "invalid ARM64 ksud");
    let ko = payload.module.as_deref().context("missing module")?;
    ensure!(module::lkm_tool(ko) == Some(tool), "模块与框架不匹配 / Wrong LKM");
    ensure!(ko.split(|&c| c == 0).any(|s| s.starts_with(b"vermagic=6.18.") && s.windows(3).any(|w| w == b"-4k")),
        "模块与内核不匹配 / Requires 6.18 4K");
    let patcher = work.join("ksud");
    OpenOptions::new().create_new(true).write(true).mode(0o700).open(&patcher)?.write_all(daemon)?;
    let module = work.join("source.ko");
    fs::write(&module, ko)?;
    let status = Command::new(patcher)
        .current_dir(work)
        .args(["boot-patch", "-b"])
        .arg(work.join("stock.img"))
        .arg("-m")
        .arg(module)
        .arg("-o")
        .arg(work)
        .args(["--out-name", "patched.img", "--kmi", HONGKONG_KMI])
        .output()?
        .status;
    ensure!(status.success(), "{} boot-patch: {status}", tool.name());
    Ok(work.join("patched.img"))
}

fn patch_magisk(work: &Path) -> Result<PathBuf> {
    let mut apk = zip::ZipArchive::new(File::open(Path::new(ASSETS).join("Magisk.apk"))?)?;
    for (entry, name) in [
        ("assets/boot_patch.sh", "boot_patch.sh"),
        ("assets/util_functions.sh", "util_functions.sh"),
        ("lib/arm64-v8a/libbusybox.so", "busybox"),
        ("lib/arm64-v8a/libmagisk.so", "magisk"),
        ("lib/arm64-v8a/libmagiskboot.so", "magiskboot"),
        ("lib/arm64-v8a/libmagiskinit.so", "magiskinit"),
        ("lib/arm64-v8a/libinit-ld.so", "init-ld"),
    ] {
        let mut out = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o700)
            .open(work.join(name))?;
        io::copy(&mut apk.by_name(entry)?, &mut out)?;
    }
    let status = Command::new(work.join("busybox"))
        .current_dir(work)
        .args(["sh", "boot_patch.sh", "stock.img"])
        .env("ASH_STANDALONE", "1")
        .env("BOOTMODE", "true")
        .env("OUTFD", "1")
        .env("KEEPVERITY", "true")
        .env("KEEPFORCEENCRYPT", "true")
        .env("PATCHVBMETAFLAG", "false")
        .env("RECOVERYMODE", "false")
        .output()?
        .status;
    ensure!(status.success(), "Magisk boot_patch.sh: {status}");
    Ok(work.join("new-boot.img"))
}

fn checked_output(path: &Path, original: &[u8], tool: RootTool, module: Option<&[u8]>) -> Result<Vec<u8>> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= SIZE as u64,
        "invalid patched image size"
    );
    let mut bytes = fs::read(path)?;
    ensure!(bytes.get(40..44) == Some(&[4, 0, 0, 0]), "expected boot header v4");
    let image = BootImage::parse(&bytes)?;
    ensure!(image.kernel.is_empty(), "expected init_boot without a kernel");
    let ramdisk = Ramdisk::decode(&image.ramdisk)?;
    let source = Ramdisk::decode(&BootImage::parse(original)?.ramdisk)?;
    let init = ramdisk.find("init").context("missing patched init")?;
    ensure!(
        init.data.starts_with(b"\x7fELF") && source.find("init").is_some_and(|old| old.data != init.data),
        "unchanged init"
    );
    match tool {
        RootTool::Magisk => {
            for name in [
                ".backup/.magisk",
                "overlay.d/sbin/magisk.xz",
                "overlay.d/sbin/init-ld.xz",
            ] {
                ensure!(ramdisk.find(name).is_some_and(|e| !e.data.is_empty()), "missing {name}");
            }
        }
        RootTool::SukiSu | RootTool::KernelSu => {
            let expected = module.context("missing selected LKM")?;
            ensure!(
                ramdisk.find("kernelsu.ko").is_some_and(|e| e.data == expected),
                "unexpected LKM"
            );
        }
    }
    bytes.resize(SIZE, 0);
    Ok(bytes)
}

fn run(tool: RootTool, slot: Slot, task: RootTask, servers: Servers) -> Result<String> {
    match task {
        RootTask::Check => Ok(release::latest(tool, servers)?.1.tag),
        RootTask::Export => {
            let saved = export_manager(tool, &bundled(tool, None)?)?;
            Ok(saved.display().to_string())
        }
        RootTask::Apply { source, kmi } => apply(tool, slot, source, kmi, servers),
    }
}

fn apply(tool: RootTool, slot: Slot, source: RootSource, kmi: Option<&str>, servers: Servers) -> Result<String> {
    check_slot(slot)?;
    let restore = source == RootSource::Restore;
    if tool != RootTool::Magisk && !restore {
        let release = fs::read_to_string("/proc/sys/kernel/osrelease")?;
        // SAFETY: sysconf reads a process-wide constant and takes no pointers.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if !transaction::accepts_lkm(&release, page) || kmi.is_some_and(|id| id != HONGKONG_KMI) {
            bail!("内核或页大小不匹配 / Unsupported LKM: {} ({page})", release.trim());
        }
    }
    let (path, before) = target(slot)?;
    match module::identify_image(&before)? {
        Framework::Stock if !restore => {}
        Framework::Installed(t) if t == tool => {}
        _ => bail!("请确认当前框架和系统版本 / Wrong framework or unknown init_boot"),
    }
    let (saved, stock) = original(slot, &before)?;
    let mut message = saved.display().to_string();
    let after = if restore {
        stock
    } else {
        let payload = match &source {
            RootSource::Online(tag) => release::download(tool, tag, servers)?,
            RootSource::Local(path) => bundled(tool, Some(path))?,
            RootSource::Bundled => bundled(tool, None)?,
            RootSource::Restore => unreachable!(),
        };
        let temp = tempfile::Builder::new().prefix("skyward-root-").tempdir_in("/tmp")?;
        let work = temp.path();
        fs::write(work.join("stock.img"), &stock)?;
        let output = match tool {
            RootTool::Magisk => patch_magisk(work),
            _ => patch_lkm(work, tool, &payload),
        }.context("修补失败 / Patch failed")?;
        let patched = checked_output(&output, &stock, tool, payload.module.as_deref())
            .context("修补结果无效 / Invalid patch")?;
        let manager = export_manager(tool, &payload)?;
        message.push_str(&format!("\n{}", manager.display()));
        patched
    };
    check_slot(slot)?;
    if after != before {
        let mut device = OpenOptions::new().read(true).write(true).open(path)?;
        transaction::replace(&mut device, &before, &after)?;
    } else {
        ensure!(module::read_init_boot(slot)?.1 == after, "init_boot changed");
    }
    Ok(message)
}
