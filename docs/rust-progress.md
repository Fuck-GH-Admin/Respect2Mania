# Rust 重构进度

基准：Python v0.1.11；dev 创建于 main 的 6e8f6389。现有 Python 发行方式保留作参照，本分支的 Rust 构建尚不是正式发行版。

## R01 — Rust 工程与 Steam 安装定位

- 已实现：Cargo 工程、按大小优化的 release profile、只读安装定位 CLI（`--locate`）、Steam VDF/ACF KeyValues 解析（UTF-8 BOM、UTF-16 LE/BE、引号与转义）、Windows 注册表/标准安装路径、Linux 原生/Flatpak/Snap 路径、旧版与新版额外 Steam 库、游戏/aa/Steam 目录手动定位。
- 依赖：仅 Windows 目标使用 `winreg = 0.55.0`，关闭默认 features；它通过成熟 Windows Registry API 绑定读取 Steam 路径。Linux 这一阶段无第三方运行时 crate。选择它是按需使用外部库，并不是禁止外部库。未引入 Unity、GUI、媒体或图像依赖，后续将逐项验证实际需求和体积。
- 已添加：与现有 Python Steam 测试对应的合成测试（外部库、失效库、旧目录配置、中文目录、Windows 转义），及 UTF-16、坏输入测试。dev 专用 Windows/Linux CI，构建、测试、记录 Cargo feature 树和原生开发二进制体积；不发布 Release。
- 验证状态：提交前执行环境无 rustc/cargo 且不能连接 Rust 下载源，因此尚未编译、运行测试或实测体积。CI 结果须按实际工作流回执补记；首次 cargo test 将生成锁文件，待取得真实 Cargo.lock 后提交并将测试同样改为 --locked。
- 仍待验证：实际 Windows 注册表与 Linux/Flatpak/Snap 安装路径，以及全部游戏资源兼容性；合成测试不能替代实机。
- 下一阶段：迁移 catalog.bin v2 读取与皮肤枚举；随后验证 Unity 资源解析库及精简 FFmpeg 的最小真实样本路径，再推进图像处理、OSK 与 GUI。

## 验收状态

当前仅为 Rust 开发骨架与 Steam 发现功能，未实现 Unity 资源提取、OSK 导出、完整 GUI 或媒体播放；不得视为完整重写完成，亦不得将当前小体积开发二进制视为 10 MB 发行目标达标。
