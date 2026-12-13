# Rust 发行构建

开发分支的 [Rust distribution candidates](../.github/workflows/rust-distribution-dev.yml) 使用 Ubuntu 24.04 生成 x86_64 AppImage。CI 在保存产物前检查完整文件大小并启动工作台。构建使用 Rust 1.99.0、仓库固定版本的 miniaudio 和裁剪后的 FFmpeg 8.1.4。

AppImage 包含工作台、四个 FFmpeg 共享库、启动器、图标和依赖许可文件。Ubuntu 24.04 候选的 glibc 下限为 2.39。图形预览使用目标系统的 OpenGL 和桌面库，工作台从系统读取可用的中文字体。每次构建的 `.audit` 目录记录实际文件大小、Cargo feature 和 glibc 符号版本。

## 本机打包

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
