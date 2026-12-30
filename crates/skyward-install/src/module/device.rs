//! The modules Magisk and KernelSU install: a folder each under
//! `/data/adb/modules`, with a `module.prop` in it, a `disable` file when it
//! is off and a `remove` file when it is to go at the next start.
//!
//! Recovery reads and marks them without running any of their own code. A
//! module whose early-boot files are cached, whose newer copy waits to be
//! merged, or that keeps files init's own scripts run, is left alone:
//! changing it here would not take effect, or would take effect halfway.

use super::{Change, Descriptor, ModuleRow, PROP_LIMIT, properties, valid_id};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;
use std::ffi::CString;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub(super) const ADB: &str = "/data/adb";
pub(super) const METADATA: &str = "/metadata";

/// A module directory and its properties, read without following links.
pub(super) struct Dir {
    pub(super) file: File,
    path: std::path::PathBuf,
}

impl Dir {
    pub(super) fn open(path: &Path) -> std::io::Result<Self> {
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)?;
        Ok(Self {
            file,
            path: path.to_path_buf(),
        })
    }

    fn file(&self, name: &str, flags: i32) -> std::io::Result<File> {
        let name = CString::new(name).map_err(std::io::Error::other)?;
        let fd = unsafe {
            libc::openat(
                self.file.as_raw_fd(),
                name.as_ptr(),
                flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    pub(super) fn child(&self, name: &str) -> std::io::Result<Self> {
        let file = self.file(name, libc::O_RDONLY | libc::O_DIRECTORY)?;
        Ok(Self {
            file,
            path: self.path.join(name),
        })
    }

    pub(super) fn flag(&self, name: &str) -> Result<bool> {
        match self.file(name, libc::O_RDONLY | libc::O_NONBLOCK) {
            Ok(file) => {
                ensure!(file.metadata()?.is_file(), "{name} is not a regular marker file");
                Ok(true)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e).with_context(|| format!("read module marker {name}")),
        }
    }

    pub(super) fn mark(&self, name: &str, present: bool) -> Result<()> {
        if self.flag(name)? == present {
            return Ok(());
        }
        if present {
            let file = self.file(name, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL)?;
            file.sync_all()?;
        } else {
            let name = CString::new(name)?;
            ensure!(
                unsafe { libc::unlinkat(self.file.as_raw_fd(), name.as_ptr(), 0) } == 0,
                "remove marker: {}",
                std::io::Error::last_os_error()
            );
        }
        self.file.sync_all()?;
        Ok(())
    }

    pub(super) fn descriptor(&self) -> Result<Descriptor> {
        let file = self.file("module.prop", libc::O_RDONLY | libc::O_NONBLOCK)?;
        ensure!(file.metadata()?.is_file(), "module.prop is not a regular file");
        properties(file)
    }

    fn entries(&self) -> std::io::Result<std::fs::ReadDir> {
        #[cfg(target_os = "android")]
        let path = format!("/proc/self/fd/{}", self.file.as_raw_fd());
        #[cfg(not(target_os = "android"))]
        let path = &self.path;
        std::fs::read_dir(path)
    }

    fn names(&self) -> Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in self.entries()? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if valid_id(&name) {
                names.push(name);
            }
        }
        Ok(names)
    }
}

pub(super) fn optional_child(dir: &Dir, name: &str) -> Result<Option<Dir>> {
    match dir.child(name) {
        Ok(dir) => Ok(Some(dir)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("open {name} without following links")),
    }
}

/// A module whose early-boot files are cached may still run after a marker
/// changes. Recovery leaves those caches and the modules they affect alone.
fn has_boot_cache(metadata: &Path) -> Result<bool> {
    for root in ["vold/ksu", "watchdog/ksu", "ksu"] {
        let dir = match Dir::open(&metadata.join(root)) {
            Ok(dir) => dir,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e).context("open KernelSU boot cache"),
        };
        match dir.file("modules.rc", libc::O_RDONLY | libc::O_NONBLOCK) {
            Ok(file) => {
                let data = file.metadata()?;
                ensure!(data.is_file(), "KernelSU modules.rc is not a regular file");
                // The manager can leave an empty or whitespace-only file;
                // a larger one is an active cache, without reading it all.
                let mut contents = Vec::new();
                file.take(PROP_LIMIT + 1).read_to_end(&mut contents)?;
                if contents.len() as u64 > PROP_LIMIT || contents.iter().any(|byte| !byte.is_ascii_whitespace()) {
                    return Ok(true);
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e).context("read KernelSU modules.rc"),
        }
        if let Some(preinit) = optional_child(&dir, "preinit")?
            && !preinit.names()?.is_empty()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn cached(adb: &Path, metadata: &Path) -> Result<bool> {
    Ok(has_boot_cache(metadata)?
        || ["ksu/modules.img", "ksu/modules_update.img", "modules.img"]
            .iter()
            .any(|name| adb.join(name).exists()))
}

pub(super) fn ordinary(dir: &Dir) -> Result<bool> {
    for name in ["initrc", "preinit"] {
        if let Some(child) = optional_child(dir, name)?
            && child.entries()?.next().transpose()?.is_some()
        {
            return Ok(false);
        }
    }
    Ok(!dir.flag("metamount.sh")? && !dir.flag("metainstall.sh")?)
}

fn row(dir: &Dir, id: &str, staged: bool, cached: bool) -> Result<ModuleRow> {
    let info = dir.descriptor()?;
    ensure!(info.id == id, "module.prop id differs from directory {id}");
    let pending = staged || dir.flag("update")?;
    Ok(ModuleRow {
        info,
        enabled: !dir.flag("disable")?,
        removing: dir.flag("remove")?,
        pending,
        editable: !pending && !cached && ordinary(dir)?,
    })
}

pub fn read() -> Result<Vec<ModuleRow>> {
    read_in(Path::new(ADB), Path::new(METADATA))
}

fn read_in(adb: &Path, metadata: &Path) -> Result<Vec<ModuleRow>> {
    let root = match Dir::open(adb) {
        Ok(dir) => dir,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).context("open /data/adb"),
    };
    let live = optional_child(&root, "modules")?;
    let next = optional_child(&root, "modules_update")?;
    let mut ids = BTreeSet::new();
    for folder in [&live, &next].into_iter().flatten() {
        ids.extend(folder.names()?);
    }
    let cached = cached(adb, metadata)?;
    let mut rows = Vec::new();
    for id in ids {
        // A staged copy wins, including a new module with no live copy.
        // A broken link or malformed entry cannot hide unrelated modules.
        let staged = next.as_ref().map(|dir| optional_child(dir, &id)).transpose();
        let (dir, pending) = match staged {
            Ok(Some(Some(dir))) => (dir, true),
            Ok(_) => match live.as_ref().and_then(|dir| dir.child(&id).ok()) {
                Some(dir) => (dir, false),
                None => continue,
            },
            Err(_) => continue,
        };
        if let Ok(module) = row(&dir, &id, pending, cached) {
            rows.push(module);
        }
    }
    rows.sort_by_cached_key(|m| m.info.name.to_lowercase());
    Ok(rows)
}

pub fn change(id: &str, action: Change) -> Result<()> {
    change_in(Path::new(ADB), Path::new(METADATA), id, action)
}

fn change_in(adb: &Path, metadata: &Path, id: &str, action: Change) -> Result<()> {
    ensure!(valid_id(id), "invalid module id");
    let root = Dir::open(adb)?;
    let dir = root.child("modules")?.child(id)?;
    let staged = optional_child(&root, "modules_update")?
        .map(|updates| optional_child(&updates, id))
        .transpose()?
        .flatten()
        .is_some();
    let module = row(&dir, id, staged, cached(adb, metadata)?)?;
    ensure!(module.editable, "模块状态已改变，请刷新 / Module is read-only");
    match action {
        Change::Enable(value) => {
            ensure!(!module.removing, "cancel removal first");
            dir.mark("disable", !value)
        }
        Change::Remove(value) => dir.mark("remove", value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn changes_are_reversible_and_never_follow_links_or_edit_updates() {
        let tmp = tempfile::tempdir().unwrap();
        let adb = tmp.path();
        let dir = adb.join("modules/test");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("module.prop"), "id=test\nname=Test\n").unwrap();
        let set = |action| change_in(adb, adb, "test", action);
        set(Change::Enable(false)).unwrap();
        set(Change::Remove(true)).unwrap();
        assert!(set(Change::Enable(true)).is_err());
        set(Change::Remove(false)).unwrap();
        assert!(dir.join("disable").exists());
        set(Change::Enable(true)).unwrap();
        symlink("module.prop", dir.join("disable")).unwrap();
        assert!(set(Change::Enable(true)).is_err());
        fs::remove_file(dir.join("disable")).unwrap();
        let staged = adb.join("modules_update/test");
        fs::create_dir_all(&staged).unwrap();
        fs::write(staged.join("module.prop"), "id=test\nname=Next").unwrap();
        assert!(set(Change::Remove(true)).is_err());
        let rows = read_in(adb, adb).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].pending && !rows[0].editable && rows[0].info.name == "Next");
    }
}
