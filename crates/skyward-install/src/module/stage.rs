//! Run the release's module installer in recovery mode. ksud's CLI
//! requires a running Android system. Never spoof sys.boot_completed or
//! run a module's update-binary as a recovery partition installer.
use super::device::{ADB, Dir, METADATA, cached, optional_child, ordinary};
use super::{Descriptor, Framework, InstallPlan, RootTool};
use anyhow::{Context, Result, bail, ensure};
use std::ffi::CString;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, BufReader, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::process::Command;
use zip::ZipArchive;

pub(crate) fn check(info: &Descriptor) -> Result<InstallPlan> {
    let Framework::Installed(tool) = super::current()? else {
        bail!("未识别当前槽的 Root，请先在系统中完成初始化 / No supported Root in init_boot");
    };
    let slot = skyward_vab::current_slot()?.context("unknown slot")?;
    ensure!(
        skyward_vab::standing(slot)? == skyward_vab::Standing::None && skyward_vab::boot::next_slot()? == slot,
        "请先完成系统更新或槽位切换 / Pending update or slot switch"
    );
    let root = Dir::open(Path::new(ADB)).context("请先在系统中初始化 Root / Initialize Root in Android first")?;
    ensure!(
        !cached(Path::new(ADB), Path::new(METADATA))?,
        "请在系统管理器中处理启动缓存 / Early boot state or module image present"
    );
    plan(&root, info, tool)
}

fn plan(root: &Dir, info: &Descriptor, tool: RootTool) -> Result<InstallPlan> {
    let live = root
        .child("modules")
        .context("请先启动系统并初始化模块目录 / Initialize modules in Android first")?;
    let current = optional_child(&live, &info.id)?;
    let pending = match optional_child(root, "modules_update")? {
        Some(updates) => optional_child(&updates, &info.id)?,
        None => None,
    };
    let mut undo_remove = false;
    let mut disabled = false;
    for dir in [&current, &pending].into_iter().flatten() {
        ensure!(
            dir.descriptor()?.id == info.id,
            "现有模块 ID 与目录不符，已保留原文件 / Existing module ID mismatch"
        );
        ensure!(
            ordinary(dir)?,
            "现有模块含启动或挂载脚本，请在系统管理器中更新 / Update this boot or mount module in Android"
        );
        // The manager can leave an update marker even after the pending copy is gone.
        dir.flag("update")?;
        disabled |= dir.flag("disable")?;
        undo_remove |= dir.flag("remove")?;
    }
    Ok(InstallPlan {
        tool,
        updating: current.is_some(),
        replace_pending: pending.is_some(),
        undo_remove,
        disabled,
    })
}

// The recovery already set up its mounts. Keep the standard install.sh
// and customize.sh contracts, confining the installer's own writes to a
// scratch tree. Third-party scripts still run with recovery privileges.
const RECOVERY: &str = r#"
TMPDIR="$WORK/tmp"
setup_flashable() { :; }
mount_partitions() { :; }
recovery_actions() { :; }
recovery_cleanup() { :; }
copy_preinit_files() { abort "! Install preinit policies from Android"; }
api_level_arch_detect() {
    API=$(getprop ro.build.version.sdk)
    ARCH=arm64
    ABI=arm64-v8a
    ABI32=armeabi-v7a
    IS64BIT=true
}
install_module
"#;

fn installer(tool: RootTool, info: &Descriptor, work: &Path, bin: &Path) -> Result<Command> {
    let mut apk = ZipArchive::new(File::open("/skyward/Magisk.apk")?)?;
    let busybox = bin.join("busybox");
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o700).open(&busybox)?;
    io::copy(&mut apk.by_name("lib/arm64-v8a/libbusybox.so")?, &mut file)?;
    let functions = match tool {
        RootTool::SukiSu => fs::read_to_string("/skyward/sukisu-installer.sh")?,
        RootTool::KernelSu => fs::read_to_string("/skyward/kernelsu-installer.sh")?,
        RootTool::Magisk => {
            let mut s = String::new();
            apk.by_name("assets/util_functions.sh")?.read_to_string(&mut s)?;
            s
        }
    };
    // Never use a second shell parser to choose the directory to remove.
    let mut script = String::new();
    let (mut root, mut id, mut extract) = (false, false, false);
    for line in functions.lines() {
        let line = if line.trim_start().starts_with("local MODULEROOT=") {
            root = true;
            "  local MODULEROOT=$WORK/modules"
        } else if line.trim_start().starts_with("MODID=") {
            id = true;
            "  MODID=$MODULE_ID"
        } else if line.trim_start().starts_with("unzip -o \"$ZIPFILE\" -x ") {
            // The upstream script otherwise continues after an I/O error.
            extract = true;
            script.push_str(line);
            " || abort \"! Unable to extract module files\""
        } else {
            line
        };
        script.push_str(line);
        script.push('\n');
    }
    ensure!(root && id && extract, "unsupported module installer");
    script.push_str(RECOVERY);
    let mut command = Command::new(busybox);
    command
        .args(["sh", "-c", &script])
        .env("ASH_STANDALONE", "1")
        .env("BOOTMODE", "false")
        .env("ZIPFILE", work.join("module.zip"))
        .env("WORK", work)
        .env("MODULE_ID", &info.id);
    if tool != RootTool::Magisk {
        command.env("KSU", "true").env("KSU_MODULE", &info.id);
        if tool == RootTool::SukiSu {
            command.env("KSU_SUKISU", "true");
        }
    }
    Ok(command)
}

pub(crate) fn install(info: &Descriptor, plan: InstallPlan, run: impl FnOnce(Command) -> Result<()>) -> Result<()> {
    ensure!(check(info)? == plan, "模块状态已改变，请重新选择 / Module state changed");
    let work = tempfile::Builder::new().prefix(".skyward-").tempdir_in(ADB)?;
    let bin = tempfile::tempdir_in("/tmp")?;
    let path = work.path().join("module.zip");
    fs::copy(crate::fuse::PACKAGE, &path).context("暂存模块失败 / Copy module ZIP")?;
    let zip = ZipArchive::new(BufReader::new(File::open(&path)?))?;
    ensure!(super::identify(zip, true)? == *info, "module changed since confirmation");
    run(installer(plan.tool, info, work.path(), bin.path())?)?;

    let staged = Dir::open(work.path())?.child("modules")?;
    let dir = staged.child(&info.id).context("模块没有生成安装目录 / Missing installer output")?;
    ensure!(
        dir.descriptor()?.id == info.id && ordinary(&dir)? && !dir.flag("remove")? && !dir.flag("update")?,
        "模块输出不符合要求 / Invalid module output"
    );
    ensure!(check(info)? == plan, "安装期间模块状态已改变 / Module changed during installation");
    let root = Dir::open(Path::new(ADB))?;
    if optional_child(&root, "modules_update")?.is_none() {
        DirBuilder::new().mode(0o755).create(Path::new(ADB).join("modules_update"))?;
    }
    let updates = root.child("modules_update")?;
    let live = optional_child(&root.child("modules")?, &info.id)?;
    if plan.disabled {
        dir.mark("disable", true)?;
    }
    let name = CString::new(info.id.as_str())?;
    // Keep a pending copy in the scratch tree until the new one is verified.
    let rename = |from: &Dir, to: &Dir| -> Result<()> {
        let flags = if plan.replace_pending { libc::RENAME_EXCHANGE } else { libc::RENAME_NOREPLACE };
        let rc = unsafe {
            libc::syscall(libc::SYS_renameat2, from.file.as_raw_fd(), name.as_ptr(), to.file.as_raw_fd(), name.as_ptr(), flags)
        };
        ensure!(rc == 0, "暂存模块失败 / Stage module: {}", io::Error::last_os_error());
        Ok(())
    };
    let cancel = match live.as_ref() {
        Some(dir) if plan.undo_remove && dir.flag("remove")? => Some(dir),
        _ => None,
    };
    rename(&staged, &updates)?;
    let verify = || -> Result<()> {
        updates.file.sync_all()?;
        ensure!(updates.child(&info.id)?.descriptor()?.id == info.id, "cannot verify staged module");
        if let Some(dir) = cancel {
            dir.mark("remove", false)?;
        }
        Ok(())
    };
    if let Err(error) = verify() {
        if let Err(revert) = rename(&updates, &staged) {
            let saved = work.keep();
            bail!("无法还原模块，请检查 {} / Rollback failed: {revert:#}", saved.display());
        }
        if let Some(dir) = cancel {
            dir.mark("remove", true)?;
        }
        updates.file.sync_all()?;
        return Err(error);
    }
    Ok(())
}
