# Skyward Recovery · 小米 18 Pro

**移植作者　小安**｜基于 [Skyward 0.6.1](https://github.com/kirklin/skyward)

适用于国行小米 18 Pro（`hongkong`）的非官方 Recovery。支持解密内部存储、管理文件、安装系统全量包和 Root 模块，背屏可同步显示任务进度。

[使用说明](#使用说明) · [系统更新](#系统更新与快照) · [Root 和模块](#root-和模块) · [首次打包 IMG](#本地构建) · [Windows 教程](#windows) · [更换底包](#更换系统版本) · [验证与恢复](#验证与恢复) · [开源许可](#开源与致谢)

| 适配项 | R6 |
| --- | --- |
| 开发参考版本 | Android 17 · `OS4.0.37.0.XFRCNXM` |
| 打包范围 | `hongkong` 新旧系统中结构兼容的原厂 `vendor_boot.img` |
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

**只想打包 IMG？** 第一次下载源码，请先[准备原厂镜像](#准备原厂镜像)，再按 [Windows](#windows) 或 [Ubuntu](#ubuntu) 的步骤操作。已经在这个目录成功编译过，只想换一个系统版本，可以直接看[更换系统版本](#更换系统版本)。

整个过程在电脑上完成，无需连接手机。`vendor_boot` 文件夹存放你提供的原厂镜像，`target` 文件夹存放生成的 Skyward 镜像。请另存一份原厂文件，留作恢复用。

**Root 组件只需下载一次。** Windows 和 Ubuntu 都把 7 个组件保存在项目根目录的 `root-assets/`，与 `build.cmd`、`build.sh` 同级。正常打包时只下载缺少的文件，看到 `(local)` 表示已从本地读取并校验。旧版保存在 `target/root-assets/` 的有效文件会在首次使用时自动迁移。

清理 `target/` 不会删除已迁移的组件，但会删除编译好的程序，下一次需要完整编译。换电脑时把 `root-assets/` 一起带过去，就能继续复用。该目录不随 Git 或纯源码 ZIP 分发。

### 准备原厂镜像

1. 在仓库首页点击 **Code → Download ZIP**，将整个压缩包解压到电脑。打开能同时看到 `build.cmd`、`build.sh` 和 `Cargo.toml` 的文件夹，后文称它为“项目根目录”。
2. 找到**准备运行这个 Recovery 的系统版本**对应的国行小米 18 Pro（`hongkong`）官方完整固件。若解压后有 `images/vendor_boot.img`，直接取这个文件。若只有 `payload.bin`，按下方步骤提取。
3. 在项目根目录新建 `vendor_boot` 文件夹，把原厂文件放进去，文件名保持为 `vendor_boot.img`。Windows 资源管理器中打开“查看 → 显示 → 文件扩展名”，防止文件被命名为 `vendor_boot.img.img`。

```text
Skyward-hongkong/
├── build.cmd
├── build.sh
├── Cargo.toml
├── scripts/
└── vendor_boot/
    └── vendor_boot.img
```

<details>
<summary>Windows 下如何从 payload.bin 提取 vendor_boot.img</summary>

从官方全量 ZIP 中解压出 `payload.bin`。从 [payload-dumper-go 发布页](https://github.com/ssut/payload-dumper-go/releases) 下载适合 Windows x64 的压缩包。把解压得到的 `payload-dumper-go.exe` 和 `payload.bin` 放到同一个空文件夹，在这个文件夹的地址栏输入 `powershell` 并回车，运行下面这条命令。

```powershell
.\payload-dumper-go.exe -p vendor_boot -o .\extracted .\payload.bin
```

将 `extracted\vendor_boot.img` 放到项目的 `vendor_boot` 文件夹。关闭提取窗口，接下来的命令在项目根目录执行。

</details>

新旧系统均可作为打包来源，前提是机型和镜像结构兼容。脚本要求 128 MiB 的 `vendor_boot` v4 镜像、4096 字节页面、唯一的 LZ4 Recovery 分片和受支持的 AVB 元数据。脚本会检查机型、分区名和镜像内的摘要。**不要把 `boot.img`、`init_boot.img` 或已经打包过的 Skyward 镜像改名后放进去。**

### Windows

以下步骤适用于 Windows 10 / 11 x64 与 PowerShell 5.1。按顺序操作，遇到错误先看[常见报错](#常见报错)。只复制代码框内的命令，不需要输入 `PS C:\...>`。

#### 1. 安装编译工具

| 顺序 | 下载 | 安装时怎么选 |
| --- | --- | --- |
| 1 | [Python for Windows](https://www.python.org/downloads/windows/) | 推荐 Python 3.13 的 64 位安装包，最低要求 3.11。使用传统安装器时勾选 **Add python.exe to PATH**。 |
| 2 | [Visual Studio Build Tools](https://visualstudio.microsoft.com/zh-hans/visual-cpp-build-tools/) | 选择“使用 C++ 的桌面开发”，保留 MSVC x64/x86 编译工具和 Windows SDK，等待安装完成。 |
| 3 | [Rustup](https://rustup.rs/) | 运行 `rustup-init.exe`，选择默认安装。下面使用 Windows 的 MSVC 工具链。 |
| 4 | [Android NDK r29](https://github.com/android/ndk/releases/tag/r29) | 下载 `android-ndk-r29-windows.zip`，解压到 `C:\Android`。找到里面直接包含 `toolchains` 文件夹的那一级目录。 |

安装完成后关闭旧终端。在资源管理器打开**项目根目录**，点击地址栏，输入 `powershell` 并回车。接下来的步骤都在这个窗口操作。

```powershell
Test-Path .\build.cmd
Test-Path .\vendor_boot\vendor_boot.img
python --version
rustup --version
```

前两行都要得到 `True`，后两行应显示版本号。前两行出现 `False` 时，先核对打开的文件夹和原厂文件名。

#### 2. 安装项目依赖

第一次在这个项目里编译需要联网。逐行执行，等每条命令结束再继续。

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install lz4==4.4.5
rustup toolchain install 1.100.0-x86_64-pc-windows-msvc --profile minimal --component clippy --target aarch64-linux-android
```

第一行创建 `.venv`，第二行将压缩库装到项目自己的 Python 环境。`build.cmd` 会自动选用这个环境，无需激活。第三行安装 Rust 编译器和 Android ARM64 标准库。已有工具的电脑无需重复安装。

#### 3. 告诉脚本工具装在哪里

下面的第一行要和你实际解压的 NDK 目录一致。例如你解压到了 `D:\Tools\android-ndk-r29`，就把引号内的内容换成这个路径。**不要把 `toolchains` 或 `bin` 写进第一行。**

```powershell
$env:ANDROID_NDK_HOME = "C:\Android\android-ndk-r29"
$env:RUSTUP_TOOLCHAIN = "1.100.0-x86_64-pc-windows-msvc"
$ndkBin = "$env:ANDROID_NDK_HOME\toolchains\llvm\prebuilt\windows-x86_64\bin"
Test-Path "$ndkBin\clang.exe"
Test-Path "$ndkBin\llvm-ar.exe"
rustc -vV
cargo --version
```

两项 `Test-Path` 应返回 `True`，`rustc -vV` 应显示 `host: x86_64-pc-windows-msvc`。这些环境变量只在当前窗口有效。下次重新打开 PowerShell 做完整编译，从本步开始。

#### 4. 生成 IMG

先运行下面这条命令，确认脚本能识别原厂文件。

```powershell
.\build.cmd --check
```

看到 `Stock OK: hongkong`、原厂摘要和 `Planned output` 后，继续运行下面这条**正式打包命令**。`--check` 只检查原厂文件，不生成 IMG，也不会检查 Rust 和 NDK。

```powershell
.\build.cmd
```

脚本会下载缺少的组件，编译 Recovery 和 `system-init`，替换原厂 Recovery 分片，再回读成品。看到 `Verified Magisk.apk` 只表示该组件已就绪。请等到最后出现 **`Verified:` 后跟完整的 IMG 路径** 和 `Checksum:`，再打开产物目录。

```powershell
explorer.exe .\target
```

**到这里 Windows 首次打包就完成了。** 找到以 `-vendor_boot.img` 结尾的文件。旁边的 `.img.sha256` 是校验文本，不用刷入手机。默认文件名包含原厂构建号和原厂 SHA-256 的前 12 位。构建号可能比完整系统版本名短，读不到时显示 `unknown`。

以本项目的参考底包为例，成品路径如下。

```text
target/Skyward-hongkong-OS4.0.37.0.XFRCN-43c844506beb-vendor_boot.img
target/Skyward-hongkong-OS4.0.37.0.XFRCN-43c844506beb-vendor_boot.img.sha256
```

### 更换系统版本

**同一台手机升级或降级后，请使用目标系统对应的原厂镜像重新打包。** 不要把上一个系统版本生成的成品直接刷到另一个版本。打包器会根据这次提供的文件记录构建号和 SHA-256，无需编辑 `devices/hongkong.toml`。

1. 先把旧的原厂文件单独备份，再把新选定的原厂镜像放到 `vendor_boot/vendor_boot.img`。
2. 如果之前已经在这个目录完整编译成功、没有修改 Rust 源码，并保留了 `target`，在项目根目录执行下方对应的一条命令。这个过程仍然需要 Python 和 lz4，无需重新配置 NDK 或 Rust。
3. 到 `target` 找本次生成的 IMG。打包脚本保留旧成品。相同底包再次打包时，用 `--out` 另取一个文件名。

**Windows PowerShell**

```powershell
.\build.cmd --from-binaries --offline
```

**Ubuntu**

```sh
sh build.sh --from-binaries --offline
```

刚下载的源码 ZIP 不含 `target`。如果换了项目目录、删除了编译产物或改了 Rust 源码，请走完整编译流程。若想保留多个原厂文件，可以通过 `--stock` 选择输入，同时指定新的输出名，例如在 Windows 上运行下面的命令。

```powershell
.\build.cmd --from-binaries --offline --stock "D:\ROM\vendor_boot.img" --out ".\target\repack-02.img"
```

> [!IMPORTANT]
> 打包检查能发现机型不符、镜像损坏和部分布局变化，无法证明文件来自小米，也无法保证每个系统版本都能正常启动、解密或驱动硬件。重建 AVB 摘要不会赋予镜像厂商签名。手动安装或恢复 Root 另有 `boot` 和 `init_boot` 版本检查，当前对应 `OS4.0.37.0.XFRCNXM`。其他版本即使能生成 IMG，也可能无法用内置工具安装或恢复 Root。

### Ubuntu

在 Ubuntu 24.04 x86_64 上安装 [Rustup](https://rustup.rs/)，下载 [NDK r29 的 Linux 压缩包](https://github.com/android/ndk/releases/tag/r29) 并解压。按[准备原厂镜像](#准备原厂镜像)放好文件，在项目根目录打开终端。若 NDK 解压到了其他位置，修改 `export` 那行的路径。

```sh
sudo apt-get update
sudo apt-get install build-essential pkg-config python3-venv
export ANDROID_NDK_HOME="$HOME/Android/android-ndk-r29"
rustup toolchain install 1.100.0 --component clippy --target aarch64-linux-android
python3 -m venv .venv
.venv/bin/python -m pip install lz4==4.4.5
sh build.sh --check
sh build.sh
```

第一次编译需要联网。最终输出 `Verified:` 后，在 `target/` 中找到 IMG 和同名的 `.sha256`。新开终端做完整编译时，记得重新设置 `ANDROID_NDK_HOME`。

### 常见报错

优先看第一条具体错误。最后的 `exit status 101` 只是 Cargo 报告编译失败，前面通常有失败原因。

| 提示 | 解决方法 |
| --- | --- |
| 无法识别 `build.cmd` | 在项目根目录运行 `.\build.cmd`，注意前面的点和反斜杠。 |
| `rustup`、`cargo` 或 `rustc` 无法识别 | 安装 Rustup 后重新打开 PowerShell。用 `where.exe rustup` 检查能否找到它。若已有独立 Rust 安装且没有 Rustup，请勿混用两套环境。 |
| `dlltool could not create import library`、`CreateProcess` | 运行 `rustc -vV` 和 `where.exe rustc`。若显示 `windows-gnu`，重新打开没有临时 MinGW 配置的 PowerShell，按 Windows 第 1 至 3 步安装并选用 MSVC。确保 Rustup 管理的 `rustc.exe` 排在旧工具链前面。 |
| `link.exe` 找不到或 `LNK1104` 提示缺少系统库 | 打开 Visual Studio Installer，选择“修改”，补装“使用 C++ 的桌面开发”和 Windows SDK，再重开终端。 |
| `Android NDK tools missing` | 检查 NDK 是否多解压了一层。以直接包含 `toolchains` 的目录为准，直到 Windows 第 3 步两次检查都返回 `True`。 |
| `.venv\Scripts\python.exe` 不存在或缺少 `lz4` | 在当前项目根目录重新执行 Windows 第 2 步的前两行。移动项目后请重新创建虚拟环境。 |
| `missing stock vendor_boot`、机型或布局错误 | 核对文件名、机型、版本和原厂来源。若结构发生变化，请保留原厂镜像，停止打包，避免强行写入。 |
| `Missing skyward binary` 或 `Missing system-init binary` | 当前目录缺少完整编译产物。去掉 `--from-binaries` 和 `--offline`，按完整编译步骤重新打包。 |
| `root-assets` 缺少文件 | 在项目根目录运行 `python scripts/root_assets.py`（Ubuntu 用 `python3`）补齐组件，无需重新编译。若出现 `SHA-256 mismatch`，先移走提示中点名的文件，再重新运行。 |
| `use --out` 或目标已存在 | IMG 或同名 `.sha256` 已存在。使用新名字，例如 `.\build.cmd --out .\target\repack-03.img`。 |
| 找不到 `repack.img` | 它是手动指定的示例文件名。以最后一行 `Verified:` 指向的文件为准。没看到成功提示时，先排查前面的错误。 |

### 可选参数和源码归档

[Windows 入口](build.cmd) 和 [Ubuntu 入口](build.sh) 都调用 [scripts/package.py](scripts/package.py)。下列参数按需要选用。

| 参数 | 用途 |
| --- | --- |
| `--check` | 只检查原厂镜像和机型配置，显示计划输出路径。 |
| `--stock PATH` | 从其他位置读取原厂 `vendor_boot.img`。 |
| `--out PATH` | 指定新的输出路径，文件名以 `.img` 结尾。 |
| `--cached-assets` | 只使用项目根目录 `root-assets/` 中的 Root 组件，缺少文件时停止。Cargo 仍可联网。 |
| `--offline` | 使用本地组件和 Cargo 依赖，默认仍会编译。 |
| `--from-binaries` | 跳过编译，复用 `target/aarch64-linux-android/release/skyward` 和 `target/system-init/aarch64-linux-android/release/system-init`。 |

打包入口会自动调用 [tools/verify-release.py](tools/verify-release.py) 回读镜像，检查原厂分片、设备树、启动参数、AVB 摘要及打入的程序和组件。成品里的机型配置会记录本次输入文件的 SHA-256，成品旁边的 `.sha256` 记录输出文件的 SHA-256。

**只要源码 ZIP 时**，在项目根目录运行 `python tools/source-archive.py`（Ubuntu 使用 `python3`）。默认生成 `target/Skyward-hongkong-source.zip`，不包含原厂镜像、编译产物或缓存。已有同名文件时，追加 `--out target/source-02.zip` 指定新文件名。

## 验证与恢复

此前的 R6 在 ARM64 模拟环境中通过 697 项测试，覆盖安装包识别、界面交互、槽位判断和设备信息读取。内核快照合并已用虚拟磁盘验证。这些结果对应此前的参考版本，跨版本打包仍需按具体底包确认兼容性。真机全量刷写、背屏、触感和 Root 尚未完成验证。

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
