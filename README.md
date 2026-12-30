# Skyward Recovery · 小米 18 Pro

**移植作者　小安**｜基于 [Skyward 0.6.1](https://github.com/kirklin/skyward)

适用于国行小米 18 Pro（`hongkong`）的非官方 Recovery。支持解密内部存储、管理文件、安装系统全量包和 Root 模块，背屏可同步显示任务进度。

[使用说明](#使用说明) · [系统更新](#系统更新与快照) · [Root 和模块](#root-和模块) · [本地构建](#本地构建) · [验证与恢复](#验证与恢复) · [开源许可](#开源与致谢)

| 适配项 | R6 |
| --- | --- |
| 系统版本 | Android 17 · `OS4.0.37.0.XFRCNXM` |
| 目标分区 | `vendor_boot`，A/B 双槽 |
| 镜像大小 | 128 MiB（134217728 字节） |

> [!WARNING]
> R6 尚未完成真机刷写验证。请先备份数据和同版本原厂镜像，确认当前槽位。仅写入对应槽位的 `vendor_boot`，不要同时覆盖两槽，也不要在系统更新或快照合并期间刷写。

![R6 界面预览，展示安装、背屏、启动槽位、AVB 状态和快照合并进度。图中使用模拟数据。](assets/hongkong-r6.png)

## 使用说明

正常进入 Recovery 时，按提示输入锁屏 PIN、密码或图案。选择「暂不解密」可以先进入主页，之后再从主页解密。

| 入口 | 功能 |
| --- | --- |
| 高级 → 文件管理 | 解密后从 `/sdcard` 打开，未解密时从 `/` 打开。返回键逐级向上，点当前路径可切换内部存储、U 盘和根目录。 |
| 安装 | 从内部存储、U 盘或 ADB 侧载选择文件。自动识别系统全量包、模块 ZIP 和分区镜像。 |
| 挂载 | 列出当前槽位的动态分区并按需只读挂载。手机系统的 `system` 分区通常挂载在 `/mnt/system`。 |
| 设置 → 背屏显示 | 默认开启。双击背屏切换时钟、电量、系统和连接信息。安装、备份、恢复及合并快照时自动显示进度。 |
| 设置 → AVB 状态 | 只读查看当前槽位、Bootloader 锁定状态、本次 Verified Boot 结果和 `vbmeta` 校验标志。 |
| 重启 → 启动槽位 | 切换前重新查询 Bootloader，阻止切到已标记为不可启动的槽位。 |

在「高级」中可以开关手电筒，在「设置」中可以开关触摸振动、调节振动强度。背屏随主屏熄灭，重新进入 Recovery 时沿用已保存的开关状态。

### 系统更新与快照

在「安装」中选择对应机型的小米官方 A/B 全量包。R6 不支持增量 OTA。系统更新可能覆盖 Recovery 和 Root，更新后不会自动补装 Root。

「安装 → 刷机后自动合并快照」默认开启，可手动关闭。仅在全量包安装成功且无需清除数据时触发。安装模块或单个镜像不会触发合并。

- **在 Recovery 中合并**　目标槽位可启动、已设为下次启动槽，且内核快照已完整映射时，Recovery 会开始合并。主屏显示进度，已开启的背屏同步显示。
- **由 Android 处理**　压缩快照、用户态快照或尚未映射的快照留到系统启动后处理。
- **合并未完成**　自动重启暂停。可从结果页进入「系统更新」查看状态。

**快照一旦开始合并，就无法再通过快照回滚。** 合并期间请保持供电。

### Root 和模块

在「高级 → Root」查看当前槽位的 Root 状态。内置 SukiSU Nova、KernelSU 和 Magisk。SukiSU Nova 和 KernelSU 还提供「检查并选用新版」及本地 `.ko` 选项，适配 `android17-6.18` 的 4 KiB 内核。

手动安装 Root 会修改当前槽位的 `init_boot`。操作前请确认 Bootloader 已解锁、存储已解密、系统更新和快照合并已结束。原厂备份和管理器 APK 保存在内部存储的 `Download/Skyward`。

1. 首次安装框架后，重启进入 Android，安装并打开对应的管理器完成初始化。
2. 安装模块时，在「安装」中选择 ZIP。Recovery 根据压缩包根目录的 `module.prop` 识别模块。核对模块名称、ID、版本和框架后滑动确认。
3. 在「高级 → Root → 模块管理」中启用、禁用模块，或标记卸载、撤销卸载。重启进入 Android 后生效。同 ID 重装会保留禁用状态。

模块脚本拥有 Recovery 权限，请只安装可信模块。涉及特殊挂载、启动缓存或依赖 Android 运行环境的模块，请在系统内用对应管理器安装。

## 本地构建

[Windows](#windows) 和 [Ubuntu](#ubuntu) 脚本都调用 [scripts/package.py](scripts/package.py)，在电脑上完成编译、打包和校验，不会刷写手机。

### 准备原厂镜像

从 `OS4.0.37.0.XFRCNXM` 官方全量包中提取原厂 `vendor_boot.img`，在项目根目录创建 `vendor_boot` 文件夹，将文件放到 `vendor_boot/vendor_boot.img`。源码包不含原厂镜像。

打包器按[机型配置](devices/hongkong.toml)检查文件大小、分片布局和摘要。其他系统版本的镜像会被拒绝。下方是**原厂输入文件**的 SHA-256。

```text
43c844506bebb2919e91fda7971ffb2d76fd407b792e75ef46251cbe3125ac56
```

### Windows

在 x86_64 主机上安装 Python 3.11 或更新版本、Rustup、Android NDK r29 和主机链接工具。使用 MSVC 时需安装 Visual Studio Build Tools 的 C++ 桌面开发组件。按实际路径修改 NDK 目录，在项目根目录打开 PowerShell。

```powershell
$env:ANDROID_NDK_HOME = "C:\Android\android-ndk-r29"
rustup toolchain install 1.100.0 --component clippy --target aarch64-linux-android
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install lz4==4.4.5
.\build.cmd --check
.\build.cmd
```

### Ubuntu

在 Ubuntu 24.04 x86_64 上安装 Rustup 和 Android NDK r29。按实际路径修改 NDK 目录，在项目根目录执行以下命令。

```sh
sudo apt-get install build-essential pkg-config python3-venv
export ANDROID_NDK_HOME="$HOME/Android/android-ndk-r29"
rustup toolchain install 1.100.0 --component clippy --target aarch64-linux-android
python3 -m venv .venv
.venv/bin/python -m pip install lz4==4.4.5
sh build.sh --check
sh build.sh
```

### 构建产物

首次构建需要联网下载依赖。`--check` 只检查原厂输入和机型。完整构建会编译 `skyward` 和 `system-init`，替换 Recovery 分片，并校验其余分片、设备树、启动配置、AVB 摘要和镜像内的组件。重建摘要不会赋予镜像厂商签名。

默认生成以下两个文件。重复构建时用 `--out` 指定新文件名，脚本会保留已有产物。

```text
target/Skyward-hongkong-OS4.0.37.0.XFRCNXM-vendor_boot.img
target/Skyward-hongkong-OS4.0.37.0.XFRCNXM-vendor_boot.img.sha256
```

| 参数 | 作用 |
| --- | --- |
| `--stock PATH` | 指定同版本原厂镜像的位置。 |
| `--out PATH` | 指定新的输出路径，文件名以 `.img` 结尾。 |
| `--cached-assets` | 从 `target/root-assets` 读取并校验已缓存的 Root 组件。 |
| `--offline` | 使用本地 Cargo 依赖和已缓存的 Root 组件。 |
| `--from-binaries` | 跳过编译，复用上一次构建的程序。修改 Rust 源码后请去掉此参数。 |

### 离线复打包与源码归档

完整构建一次后，可复用已有程序和组件。以下命令依次生成 `target/repack.img`、回读校验镜像、打包源码。只需源码包时，可单独执行最后一行。

**Windows PowerShell**

```powershell
.\build.cmd --from-binaries --offline --out target/repack.img
.\.venv\Scripts\python.exe tools/verify-release.py target/repack.img --stock vendor_boot/vendor_boot.img
python tools/source-archive.py
```

**Ubuntu**

```sh
sh build.sh --from-binaries --offline --out target/repack.img
.venv/bin/python tools/verify-release.py target/repack.img --stock vendor_boot/vendor_boot.img
python3 tools/source-archive.py
```

源码包默认生成在 `target/Skyward-hongkong-source.zip`。已有同名文件时，用 `--out` 指定新的 ZIP 路径。

## 验证与恢复

R6 在 ARM64 模拟环境中通过 697 项测试，覆盖安装包识别、界面交互、槽位判断和设备信息读取。内核快照合并已用虚拟磁盘验证。Windows 上从源码包独立构建得到的镜像与 R6 成品逐字节一致。真机全量刷写、背屏、触感和 Root 尚未完成验证。

- **恢复 Recovery**　在 Bootloader Fastboot 中用 `fastboot getvar current-slot` 核对槽位，再将同版本原厂 `vendor_boot` 恢复到受影响的槽位。
- **撤销 Root 或切换框架**　在当前框架页选择「从备份恢复原厂镜像」，写回同槽位、同版本的原厂 `init_boot`。若无法进入 Recovery，请使用电脑上保留的原厂备份。单独恢复 `vendor_boot` 不会撤销 Root。

## 开源与致谢

本移植沿用上游 [Skyward](https://github.com/kirklin/skyward) 的 [AGPL-3.0-or-later](LICENSE) 许可。上游版权声明为 Copyright (C) 2026 Kirk Lin。

设备配置、背屏、文件管理、Root 和打包逻辑参考或改编自 `Skyward-madrid-main`。模块管理参考该项目的 `crates/skyward/src/modules.rs` 和 [Kinaxie/skyward](https://github.com/Kinaxie/skyward)。本移植增加了本机触控适配、首屏可选解密、模块自动识别、快照合并检查、不可启动槽位拦截和 AVB 状态查看。

| 组件 | 官方发布 | 对应源码 | 使用范围 |
| --- | --- | --- | --- |
| SukiSU Nova v3.0.0 | [发布与管理器](https://github.com/SukiSU-Nova/SukiSU-Nova/releases/tag/v3.0.0) | [源码与许可](https://github.com/SukiSU-Nova/SukiSU-Nova/tree/v3.0.0) | 官方管理器 APK 及其中的 ARM64 ksud、Android 17 / 6.18 LKM、同版本 installer.sh |
| KernelSU v3.3.1 | [发布与管理器](https://github.com/tiann/KernelSU/releases/tag/v3.3.1) | [源码与许可](https://github.com/tiann/KernelSU/tree/v3.3.1) | 官方管理器 APK 及其中的 ARM64 ksud、Android 17 / 6.18 LKM、同版本 installer.sh |
| Magisk v31.1 | [发布与管理器](https://github.com/topjohnwu/Magisk/releases/tag/v31.1) | [源码与许可](https://github.com/topjohnwu/Magisk/tree/v31.1) | 官方 APK 中的脚本和 ARM64 工具 |

构建时按 [scripts/root_assets.py](scripts/root_assets.py) 中的版本和摘要获取组件。镜像包含这些组件，源码包不含下载缓存和原厂镜像。

分发时请保留上游版权、许可、修改说明、对应源码、依赖锁文件和构建脚本。Kirk Mono 随附[字体许可](resources/fonts/KirkMono-OFL.txt)。第三方组件、MiSans、图标、预览素材和原厂文件各自的分发条件以其授权为准。
