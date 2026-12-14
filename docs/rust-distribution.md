# Rust 发行构建

开发分支的 [Rust distribution candidates](../.github/workflows/rust-distribution-dev.yml) 生成 Linux 与 Windows 的 x86_64 候选包。CI 检查完整文件大小和 Windows 的普通权限清单，在 Linux 启动打包后的工作台。两平台还会用成品运行命令行验收，读取合成 Addressables 目录并导出混合键数的 `.osk`。Windows 环节在原生 Windows runner 下载并执行交叉编译产物。构建使用 Rust 1.99.0、仓库固定版本的 miniaudio 和裁剪后的 FFmpeg 8.1.4。

[Rust 发行工作流](../.github/workflows/release.yml) 复用同一构建及验证任务。版本标签必须匹配工作台的 Cargo 版本。通过验证后会创建发布草稿，附带 AppImage、EXE 以及两种构建对应的 FFmpeg 源码和编译设置。草稿的安装与使用说明由 README 提供。

AppImage 包含工作台、四个 FFmpeg 共享库、启动器、图标和依赖许可文件。Ubuntu 24.04 候选的 glibc 下限为 2.39。图形预览使用目标系统的 OpenGL 和桌面库，工作台从系统读取可用的中文字体。每次构建的 `.audit` 目录记录实际文件大小、Cargo feature 和 glibc 符号版本。

目录和保存窗口使用与 egui 0.31 匹配的 egui-file-dialog 0.10.0。工作台复用该组件的路径编辑、键盘操作和磁盘浏览。组件依赖 directories 和仅启用磁盘功能的 sysinfo，许可证随候选包收录。 [egui-file-dialog 源码及发行记录](https://github.com/jannistpl/egui-file-dialog)

## Linux AppImage

在目标 Linux 基线系统编译，使用下面的相同配置。`APPIMAGE_TOOLS_DIR` 指向包含 `appimagetool`、`runtime` 和 `runtime-license.txt` 的目录。工具的版本、来源和校验值见工作流及打包脚本。

```bash
bash packaging/rust/prepare-miniaudio.sh
bash packaging/rust/ffmpeg-minimal-linux.sh
export MINIAUDIO_DIR="$PWD/build/miniaudio-source"
export FFMPEG_DIR="$PWD/build/ffmpeg-probe/install"
export FFMPEG_SOURCE_DIR="$PWD/build/ffmpeg-probe/source"
export CARGO_TARGET_DIR="$PWD/build/distribution-target"
export RUSTUP_TOOLCHAIN=1.99.0
cargo build --release --locked --features video --manifest-path rust-gui/Cargo.toml
bash packaging/rust/linux-appimage.sh "$CARGO_TARGET_DIR/release/respect2mania-gui" \
  build/distribution/Respect2Mania-linux-x86_64.AppImage
```

用 `--appimage-extract-and-run` 在缺少 FUSE 挂载的环境试跑。用 `--appimage-extract` 解开后，可在 `usr/lib` 替换 ABI 兼容的 FFmpeg 库，再运行 `squashfs-root/AppRun`。CI 单独保存对应的 FFmpeg 源码包和编译选项。 [FFmpeg 分发说明](https://www.ffmpeg.org/legal.html) · [AppImage 运行时](https://github.com/AppImage/type2-runtime/tree/20251108)

## Windows EXE

Windows 包带有原生工作台、四个 FFmpeg DLL 和许可材料。首次启动时把随包组件写入当前用户的 `%LOCALAPPDATA%\Respect2Mania\runtime`，后续启动复用同一个版本的文件。启动器的 Windows 执行清单为 `asInvoker`，与当前用户使用同一权限。 [Windows 应用清单](https://learn.microsoft.com/en-us/windows/win32/sbscs/application-manifests)

Windows 候选包在 Windows 10 22H2 上验证。工作台通过 wgpu 选择系统 Direct3D 12，可使用硬件适配器，也可使用 Windows 自带的软件适配器。普通账号在仅提供 OpenGL 1.1 的虚拟显卡上也能打开预览。Windows 构建只选择 eframe 的 wgpu 后端和 DX12 实例，wgpu 24 的原生依赖树仍包含编译进来的 Vulkan 和 GLES。新增依赖的许可证与启用项随候选包记录。切换后完整 EXE 从 4,434,944 增至 5,352,960 字节。 [Microsoft DirectX WARP 指南](https://learn.microsoft.com/en-us/windows/win32/direct3darticles/directx-warp)

构建使用 `x86_64-pc-windows-gnu` 和 MinGW-w64。脚本的 Python 仅用于生成归档、收集许可和验证 PE 清单。需要 `pefile`、`xz` 和 `nasm`，安装步骤见工作流。

```bash
bash packaging/rust/prepare-miniaudio.sh
bash packaging/rust/ffmpeg-minimal-windows.sh
export MINIAUDIO_DIR="$PWD/build/miniaudio-source"
export FFMPEG_DIR="$PWD/build/ffmpeg-windows/install"
export FFMPEG_SOURCE_DIR="$PWD/build/ffmpeg-probe/source"
export RUSTUP_TOOLCHAIN=1.99.0
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
export CARGO_TARGET_DIR="$PWD/build/distribution-target"
target=x86_64-pc-windows-gnu
rustup target add "$target"
cargo build --release --locked --features video --target "$target" --manifest-path rust-gui/Cargo.toml
bash packaging/rust/windows-exe.sh "$CARGO_TARGET_DIR/$target/release/respect2mania-gui.exe" \
  build/distribution/Respect2Mania-windows-x86_64.exe
```

用 `Respect2Mania-windows-x86_64.exe --extract <新目录>` 取出原有组件。若要更换 ABI 兼容的 FFmpeg DLL，在解开的目录中替换后运行 `Respect2Mania-workbench.exe`。CI 保留对应源码、编译选项和 DLL 导入清单。 [FFmpeg 分发说明](https://www.ffmpeg.org/legal.html)

## 从 Rust 源码调试

Linux 安装构建工具后运行 `./launch.sh`。脚本准备上文固定的原生依赖，用 Cargo 编译并启动当前工作树。也可设置 `MINIAUDIO_DIR` 和 `FFMPEG_DIR` 复用已有的构建目录。

Windows 开发机使用 Rust 1.99.0 的 `x86_64-pc-windows-gnu` target，PATH 中需要 MinGW-w64 的 `gcc.exe`。用上面的命令或 CI 构建 miniaudio 和 Windows FFmpeg，保留头文件、导入库和 DLL。把目录放在 `build/miniaudio-source` 与 `build/ffmpeg-windows/install`，或分别设置 `MINIAUDIO_DIR` 和 `FFMPEG_DIR`，即可从项目目录运行 `launch.cmd`。给脚本传 `--version` 可检查源码构建是否启动。
