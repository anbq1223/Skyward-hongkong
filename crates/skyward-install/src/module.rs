//! Android root framework modules. A module ZIP can also carry an
//! update-binary. Never send it to the partition-writing script path.
use anyhow::{Context, Result, ensure};
use std::io::{self, Read, Seek, SeekFrom};
use zip::{CompressionMethod, ZipArchive};

#[cfg(unix)]
pub mod device;
#[cfg(target_os = "android")]
pub(crate) mod stage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootTool {
    SukiSu,
    KernelSu,
    Magisk,
}

impl RootTool {
    pub const ALL: [Self; 3] = [Self::SukiSu, Self::KernelSu, Self::Magisk];

    pub fn name(self) -> &'static str {
        match self {
            Self::SukiSu => "SukiSU Nova",
            Self::KernelSu => "KernelSU",
            Self::Magisk => "Magisk",
        }
    }

    pub fn version(self) -> &'static str {
        match self {
            Self::SukiSu => "v3.0.0 · LKM",
            Self::KernelSu => "v3.3.1 · LKM",
            Self::Magisk => "v31.1",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Framework {
    #[default]
    Unknown,
    Stock,
    Installed(RootTool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleRow {
    pub info: Descriptor,
    pub enabled: bool,
    pub removing: bool,
    pub pending: bool,
    pub editable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallPlan {
    pub tool: RootTool,
    pub updating: bool,
    pub replace_pending: bool,
    pub undo_remove: bool,
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Enable(bool),
    Remove(bool),
}

const PROP_LIMIT: u64 = 64 << 10;
pub(crate) const PROP: &str = "module.prop";

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id != "." && id != ".." && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn properties(file: impl Read) -> Result<Descriptor> {
    let mut text = String::new();
    file.take(PROP_LIMIT + 1).read_to_string(&mut text)?;
    ensure!(text.len() as u64 <= PROP_LIMIT && !text.contains('\0'), "invalid module.prop");
    let mut ids = text.lines().filter_map(|s| s.strip_prefix("id="));
    let id = ids.next().context("module.prop 缺少 id / Missing module id")?;
    ensure!(valid_id(id) && ids.next().is_none(), "无效或重复的模块 ID / Invalid module id");
    let field = |key: &str, limit| {
        text.lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap_or_default()
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(limit)
            .collect::<String>()
    };
    let name = field("name=", 100);
    Ok(Descriptor {
        id: id.into(),
        name: if name.is_empty() { id.into() } else { name },
        version: field("version=", 64),
        author: field("author=", 96),
        description: field("description=", 384),
    })
}

/// Inspect the directory on selection. Read every file and verify its CRC
/// only from the local copy, before giving it to the framework installer.
pub(crate) fn identify<R: Read + Seek>(mut zip: ZipArchive<R>, verify_data: bool) -> Result<Descriptor> {
    use crate::package::{METADATA, PAYLOAD, PROPERTIES};
    ensure!(
        zip.len() <= 32768 && zip.central_directory_start() <= 2 << 30,
        "module ZIP is too large"
    );
    for name in [
        PAYLOAD,
        PROPERTIES,
        METADATA,
        "META-INF/com/android/metadata.pb",
        skyward_systems::package::MANIFEST,
    ] {
        ensure!(
            zip.index_for_name(name).is_none(),
            "混合系统包和模块 / Ambiguous system and module ZIP"
        );
    }
    let info = properties(zip.by_name(PROP)?)?;
    ensure!(
        info.id.len() >= 2 && info.id.as_bytes()[0].is_ascii_alphabetic(),
        "invalid module id"
    );
    let mut total = 0u64;
    let mut ranges = Vec::with_capacity(zip.len());
    let directory = zip.central_directory_start();
    for n in 0..zip.len() {
        let entry = zip.by_index(n)?;
        let name = entry.name();
        let path = name.strip_suffix('/').unwrap_or(name);
        ensure!(
            !entry.is_symlink()
                && !name.contains(['\\', '\0'])
                && name.as_bytes() == entry.name_raw()
                && !path.split('/').any(|s| matches!(s, "" | "." | "..")),
            "模块 ZIP 路径不安全 / Unsafe module ZIP entry"
        );
        ensure!(
            matches!(entry.compression(), CompressionMethod::Stored | CompressionMethod::Deflated),
            "unsupported module compression"
        );
        ensure!(
            matches!(name, "initrc/" | "preinit/") || !matches!(
                path.split('/').next(),
                Some("initrc" | "preinit" | "metainstall.sh" | "metamount.sh")
            ),
            "此模块需要在系统管理器内安装 / Use the Android manager for this module"
        );
        let size = entry.size();
        total = total.checked_add(size).context("invalid module size")?;
        ensure!(total <= 2 << 30, "module is over 2 GiB");
        let end = entry
            .data_start()
            .and_then(|start| start.checked_add(entry.compressed_size()))
            .context("invalid ZIP offset")?;
        ensure!(end <= directory, "module entry outside ZIP data");
        ranges.push((entry.header_start(), end));
        if verify_data {
            ensure!(io::copy(&mut entry.take(size + 1), &mut io::sink())? == size, "invalid ZIP size");
        }
    }
    ranges.sort_unstable();
    ensure!(ranges.windows(2).all(|pair| pair[0].1 <= pair[1].0), "overlapping module entries");
    // ZipArchive collapses duplicate names. BusyBox may extract both.
    // These small modules must agree with the normal ZIP directory count.
    let count = zip.len();
    let tail = 22 + zip.comment().len() as i64;
    let mut reader = zip.into_inner();
    reader.seek(SeekFrom::End(-tail))?;
    let mut end = [0; 12];
    reader.read_exact(&mut end)?;
    ensure!(
        &end[..4] == b"PK\x05\x06" && usize::from(u16::from_le_bytes([end[10], end[11]])) == count,
        "duplicate or invalid module entries"
    );
    Ok(info)
}

#[cfg(target_os = "android")]
mod detect;
#[cfg(target_os = "android")]
pub use detect::{SIZE, current, identify_image, is_stock, lkm_tool, read_init_boot};
