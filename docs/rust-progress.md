# Rust 重构进度

基准：Python v0.1.11；dev 创建于 main 的 6e8f6389。现有 Python 发行方式保留作参照，本分支的 Rust 构建尚不是正式发行版。

## R01 — Rust 工程与 Steam 安装定位

- 已实现：Cargo 工程、按大小优化的 release profile、只读安装定位 CLI（`--locate`）、Steam VDF/ACF KeyValues 解析（UTF-8 BOM、UTF-16 LE/BE、引号与转义）、Windows 注册表/标准安装路径、Linux 原生/Flatpak/Snap 路径、旧版与新版额外 Steam 库、游戏/aa/Steam 目录手动定位。
- 依赖：仅 Windows 目标使用 `winreg = 0.55.0`，关闭默认 features；它通过成熟 Windows Registry API 绑定读取 Steam 路径。Linux 这一阶段无第三方运行时 crate。选择它是按需使用外部库，并不是禁止外部库。未引入 Unity、GUI、媒体或图像依赖，后续将逐项验证实际需求和体积。
- 已添加：与现有 Python Steam 测试对应的合成测试（外部库、失效库、旧目录配置、中文目录、Windows 转义），及 UTF-16、坏输入测试。dev 专用 Windows/Linux CI，构建、测试、记录 Cargo feature 树和原生开发二进制体积；不发布 Release。
- 验证状态：提交前执行环境无 rustc/cargo 且不能连接 Rust 下载源，因此尚未编译、运行测试或实测体积。CI 结果须按实际工作流回执补记；首次 cargo test 将生成锁文件，待取得真实 Cargo.lock 后提交并将测试同样改为 --locked。
- 仍待验证：实际 Windows 注册表与 Linux/Flatpak/Snap 安装路径，以及全部游戏资源兼容性；合成测试不能替代实机。
- 下一阶段：迁移 catalog.bin v2 读取与皮肤枚举；随后验证 Unity 资源解析库及精简 FFmpeg 的最小真实样本路径，再推进图像处理、OSK 与 GUI。

## R02 — Addressables v2 资源目录与皮肤枚举

- 已实现：catalog.bin v2 标头、数据块、ASCII/UTF-16 LE、分段字符串、去重位置表、依赖资源包名称及类型解析；识别现有 10 类资源前缀，将五类可选择皮肤按 Python 基准规则过滤并排序（包含 Coolbomb Preview 后缀、Combo 父目录、GameObject 筛选）。
- 新增 CLI `--list [--game <目录>]`：枚举本地游戏安装中的音符、Gear、判定、Coolbomb 和连击目录；包含自定义音符入口。此阶段不枚举音效，不支持 OSK 导出或预览。
- 对非法偏移、截断、错误编码、循环分段字符串、非法 bundle 文件名和不支持的 catalog 版本返回可读错误；新增纯合成二进制 fixture 和错误路径测试。目录读取不依赖 Unity 通用运行时；未引入新 crate。
- 修正 R01 的 Windows Registry hive 类型引用（由 winreg 公共常量推断实际类型），不需要新增 Windows API 依赖。
- 验证：对照 Python 源码和 winreg 公共 API；R01 CI 已启动，R02 提交前尚无本地 Rust 编译结果。真实 catalog.bin 与 Python 枚举结果仍待实机差分验证。Unicode 排序使用 Rust 小写比较，尚未验证非 ASCII 特殊 casefold 差异。
- 后续：真实资源对照、Unity Bundle/SerializedFile + TPK + texture 最小功能验证、精简媒体依赖，以及 OSK 导出核心迁移。

## 验收状态

当前为 Rust 开发骨架、Steam 发现及 Addressables 目录枚举功能，未实现 Unity 资源提取、OSK 导出、完整 GUI 或媒体播放；不得视为完整重写完成，亦不得将当前小体积开发二进制视为 10 MB 发行目标达标。
