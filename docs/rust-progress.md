# Rust 重构进度

> 当前 Rust 候选已经用本机 DJMAX 安装验证了素材读取、原版舞台、OSK 试玩与 1K–10K 导出。Linux AppImage 和 Windows EXE 均小于 10 MB，候选构建和成品自检已通过。osu!lazer 已在 Linux 和原生 Windows 打歌。Wine stable 能从已安装目录启动整包并跑完 4K 对照谱，首次激活 50,400 帧的整包仍可能退出。Windows 虚拟机中的原生 stable 已完成官方更新，图形上下文初始化仍阻挡导入和打歌验收。以下条目按开发时间记录，最新结果见 [本机验收记录](rust-local-verification.md)。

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

## R02 实测回执（CI 48844404877）

- Windows x64 与 Ubuntu 22.04 x64 两个任务均成功；每个平台 8 项测试全部通过（Steam 3、catalog 5）。
- Windows 开发 EXE：288,256 字节；Linux 开发 ELF：481,776 字节；均成功执行 --version / --help。
- R01 首次 CI 的 Windows 编译失败为 HKEY 类型未导入，已在 R02 修复并由 Windows CI 确认。R01 Linux 3 项测试通过，开发 ELF 399,856 字节。
- 证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48844404877
- 以上均为 CI 合成样本和部分实现二进制的实测数据，不是实际游戏资源验收，也不包含最终 GUI、Unity 解码、视频、音频、AppImage 封装和许可材料。

## R03 — 最小 FFmpeg 构建探针与实机目录差分入口

- 已添加独立 Linux 构建实验（不更改现有 Python Release，不将 FFmpeg 或 C 探针加入 Rust 运行时）：固定 FFmpeg n8.1.4 上游 commit，从 disable-all/autodetect-disabled 起步，只启用 avutil/avcodec/avformat/swscale、本地 file 协议、MOV/Matroska demuxer、H.264/VP8 decoder/parser。关闭 CLI、编码器、网络、设备、滤镜、无关第三方编解码和 GPL/nonfree 模式。
- 使用 CI 中独立的系统 FFmpeg 生成两段合成视频；使用新构建的共享库直接进行解封装、视频帧解码、RGBA 转换与回跳 seek 测试；系统 FFmpeg 仅是生成测试样本的开发工具，不进入候选发行内容。审计真实启用编解码器、配置、运行链接路径、strip 后各动态库大小及压缩总量；只上传审计日志，不上传第三方库。
- 新增 scripts/verify_rust_catalog.py：对指定实际 DJMAX 安装，将 Rust --list 的五类资源清单与原 Python catalog 逐项比较；不需要上传或修改游戏资源。未实际运行真实游戏验证。
- Rust CI 额外保存并打印实际生成的 Cargo.lock，供后续提交锁文件；本次尚未取得锁文件，未冒充已锁定全部传递版本。
- R03 验证状态：FFmpeg 探针、差分工具尚未在实际 CI/本机游戏中运行，需按回执补记；当前不是生产媒体实现。Windows FFmpeg 构建及 LGPL 正式分发/重新链接安排尚待验证，完整包目标仍未验收。

## R03 实测回执

- FFmpeg Linux probe CI 48845171106 成功；仅 H.264/VP8 decoder、MOV/Matroska demuxer，合成 MP4/WebM 的解码、seek 与 RGBA 转换均通过，strip 后复测通过。
- libavcodec 1,158,736 B；libswscale 842,536 B；libavutil 699,232 B；libavformat 442,824 B；合计 3,143,328 B。包含动态库版本链接的 tar.xz 压缩流为 924,936 B。不是最终 AppImage/EXE 的大小，也没有计入许可材料或应用本身。
- FFmpeg 构建显示 LGPL 2.1 or later；实际分发义务、Windows 构建和真实 DJMAX 视频仍待验证。证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48845171106
- R03 Rust CI 48845170874 双平台成功。8 项合成测试/平台，尚无实际游戏资源验收。

## R04 — UnityFS 随机读取

- 从 Python bundle.py 迁移 UnityFS 7/8 文件头、块目录、尾置目录、16 字节对齐、按需块解压、跨块随机读、内部文件范围及 Seek/Read 视图。限定与基准一致的无压缩和 LZ4/LZ4HC；不凭空假设游戏需要 LZMA。
- 使用 lz4_flex 0.11.6，关闭默认 features，仅启用 std、safe-decode；不引入 LZ4 frame、hash 或其他压缩格式。该版本包含 0.11 系列的 2026-0041 解码安全修复。保留安全检查，分块缓存最多 32 块且总上限 64 MiB。
- 提供 --bundle-info <文件> 只读目录探测，不解出到磁盘；含合成双块、对齐、尾置目录、LZ4、损坏数据和越界检查测试。还未解析 SerializedFile/TPK 或纹理对象。
- 维护本机验收清单 docs/rust-local-verification.md。开发、合成测试和 CI 不等待本机游戏，真实数据兼容性单独标注。
- 验证：R04 CI 待回执，Cargo.lock 需在新增依赖解析后取实际生成的版本并提交。

## R04 实测回执

- CI 48847040960 Windows/Linux 双平台各 10 项合成测试通过，开发二进制分别 302,080 B / 494,064 B。真实 bundle 仍待本机差分。
- 已取得 Linux CI 实际生成的 Cargo.lock（包含 lz4_flex 0.11.6），作为本次扩展依赖的解析基线。证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48847040960

## R05 — 音符图像变换、键位映射和 OSK 写入核心

- 迁移 1K–10K 列宽、原始模式键位映射及 8K L/R 选项、皮肤命名和文件名处理。
- 自定义球形/砖形音符、RGB 默认配色、每列独立形状/音符色/轨道色、50–100% 透明边距缩放、保持 alpha 的原图染色，短键和长键头/身/尾以及动画帧变换。自定义形状以基准相同的 3x 采样和 Lanczos 下采样，Pillow 边缘像素差分仍需实际比较。
- 新增独立 OSK writer：UTF-8 BOM/CRLF skin.ini、General/Fonts/Mania 配置、PNG 和存储式 ZIP、素材复用、支持追加 HUD JSON 和原音频字节；拒绝不安全路径、重复文件与覆盖既有文件。新增 --custom-demo 输出 1K–10K 自定义音符样包。这不是完整 DJMAX 皮肤转换。
- 依赖：image 0.25.6 关闭默认，仅 png；zip 2.4.2 关闭默认，使用 Stored，不启用 Deflate/BZip2/Zstd/加密等。暂保持现有 Rust 1.85.1。所有传递版本将根据本次 CI 实际生成的新锁文件更新，之后使用 --locked。
- 验证：R05 新增测试及实际生成样包尚待 CI。真实资源接入、GUI、音频、媒体生产后端和实机客户端仍未完成。

## R05 实测回执

- CI 48847704750 Linux 14 项合成测试全部通过，开发 ELF 764,400 B；Windows 的测试、构建、启动检查均已通过。真实游戏资源及客户端仍待验收。
- 本次提交采用该 CI 实际生成的完整 Cargo.lock；后续测试使用 --locked。
- 证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48847704750

## R06 — 谱面时钟、Unity 曲线、osu! 试玩核心

- 迁移 DJMAX 多段 BPM 时钟、tick/time 双向换算与长键计数；Unity 标量/逐分量曲线采样（Hermite/加权 Bezier、阶跃、无限斜率和速度/时长限制）。
- 迁移 osu!mania 1K–10K 试玩谱面、SV 距离计算、键位标签、判定窗口、按键/长键释放、断连与重抓限制、连击、血量；生成合成节拍音、WAV、OSZ 对照谱。
- 新增 --practice-demo <键数> <路径>；共享 OSK 的不覆盖发布逻辑。对照谱使用 Stored ZIP，未引入额外压缩算法；客户端实际兼容性仍待实机验收。
- 不新增 crate。CI 增加实际运行 Rust EXE/ELF 生成自定义 OSK 和练习 OSZ 的 smoke，全部合成，不含游戏素材。
- 本机待测：长键/变速/键位实机行为、曲线与原版 prefab 对照、osu! 实机导入。真实 Unity 对象解析及 GUI/音频设备/生产视频仍未完成。
- R06 CI 待回执。

## R06 实测回执（Linux）

- CI 48848693306 Linux 19 项合成测试通过，开发 ELF 817,648 B，实际 --custom-demo 与 --practice-demo 成功生成 OSK/OSZ；Windows 最终回执待补。
- R05 Windows 14 项通过，开发 EXE 563,200 B。证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48847704750
- R06 证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48848693306 。仍非完整发行体积或实机验证。

## R07 — Unity 对象解析库独立评估

- 新建 experiments/unity-probe 独立 Cargo manifest，候选 unityrs 1.0.0 关闭默认 features，仅启用 texture；不将它加入主程序的 Cargo.lock 或已验证依赖图。它宣称兼容 UnityPy 1.25.2 并提供对象、TypeTree/TPK、纹理解码 API；与现有 UnityPy 1.25.4 的差异必须实际验证。
- 按上游文档使用独立 Rust 1.99.0 工具链；根项目仍使用已通过的 1.85.1。CI 打印解析后的依赖/feature/许可清单、准确 API 摘要，构建候选对象扫描器并以自行生成的 Unity SerializedFile v17 / UnityFS v7 测试资源验证对象 metadata。探针仅用于评估，不作为发行应用。
- 当前探针只调用对象枚举，未实际调用纹理解码；不得将其二进制大小视为纹理后端完整体积。后续应验证 RGBA32/BC7/ASTC、嵌入和剥离 TypeTree、外部 CAB 引用、MonoBehaviour、Sprite、流式资源和 TPK，再决定是否接入及如何裁剪格式。
- UnityRS 版本/API/工具链与构建仍待 CI 回执；若不可用，重新评估成熟备选而不是默认自行实现全量解析器。
- 本机游戏资源不需要上传；CI synthetic fixture 与真实游戏验证严格区分。

## R06 实测回执（双平台补齐）

- CI 48848693306 两个平台各 19 项测试全部成功，实际运行开发 EXE/ELF 生成自定义 OSK 和练习 OSZ。Windows 620,544 B、Linux 817,648 B。合成样本，无实际游戏素材。
- 证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48848693306

## R07 实测回执

- CI 48849149679 两个平台均在依赖解析阶段失败：Cargo 报 no matching package named `unityrs` found。虽然 docs.rs 有 unityrs 1.0.0 文档，但实际 CI 无法解析该版本，不能宣称可用。Rust 1.99.0 安装本身成功。根工程不受影响。
- 证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48849149679

## R08 — 替代解析库与独立纹理格式验证

- 对象解析实验改为 `unity-asset-binary = 0.2.0`，关闭默认 features，使用其公开 SerializedFileParser / BundleParser API 重跑相同非游戏 fixture；不将它加入生产依赖。该候选提供 TypeTree/对象元数据等 API；剥离 TypeTree、外部引用、实际 Unity 版本和功能裁剪仍需确认。
- 并行独立 texture-probe：固定 texture2ddecoder 0.1.2，关闭默认 alloc/Crunch；只调用 BC1、BC3、BC7、ASTC LDR 方块，校验 RGBA 通道顺序、裁边、透明度、尺寸和截断错误。以精确构造的纯合成块验证，不使用游戏素材。无运行时 Python、无图形/音频/图像导出库。
- 这些实验的独立二进制体积不能直接加总推算最终发行包。仅验证已调用的格式；第三方许可与真实格式覆盖仍需审计。两组 CI 尚待回执。根项目保持 R06 锁定依赖，不假定任一新候选已经可用。

## R08 实测回执

- CI 48849855302：unity-asset-binary 0.2.0 对象枚举在 Windows 与 Linux 均通过（合成裸 SerializedFile 与 UnityFS）。独立扫描器 Windows 1,643,520 B / Linux 1,991,936 B；尚非完整对象/纹理后端。上游 parser 的传递压缩/regex/serde 依赖需继续审计，不将整套库直接打包。
- texture2ddecoder 0.1.2 无 alloc 构建在两个平台均失败；crnlib、crunch、unitycrunch、pvrtc 的条件编译路径报错。根工程 CI 48849855480 成功，19 项合成测试/平台。
- 证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48849855302

## R09 — 资源读取桥接与纹理解码重试

- 纹理候选显式开启 alloc（上游无 alloc 编译路径错误），保持只调用 BC1/3/7/ASTC；以 release LTO/strip 后实际产物为准，不因为启用 alloc 就声称所有功能均被分发或均被裁掉。
- 将已通过 CI 的 SerializedFileParser 接入原生 UnityFS 有界读取器的独立实验：读取指定 SerializedFile 条目而非完整解压整个包；限制单个序列化文件 256 MiB，检查目录标志、对象 ID、对象数据长度，支持按 path ID 查验合成 TextAsset 的精确字节内容。提供 --bundle-entry <bundle> <entry> 与 --expect-fixture 模式。仍未将它加入主程序发行依赖。
- 本机 --bundle-entry 可用于确认 CAB 数据及读取；真实 Unity 类型树、剥离类型、PPtr、Sprite 和流式纹理解析仍未完成。CI 需确认 R09 实现；不把候选试验宣称为完整转换后端。

## R10 — 原生 GUI 可运行工作台（第一阶段）

- 新建 rust-gui 独立 Cargo 工程，复用主工程的 Steam、catalog、NoteDesign、OSK、PracticeState 等真实 Rust 模块。采用 eframe 0.31.1，关闭默认 features，只启用 glow、default_fonts、x11、wayland；不启用 wgpu、WebView、Qt、持久化或额外文件对话框框架。单独解析依赖并称重，待验证后并入正式发行路径。
- 实现可交互的安装目录自动定位/手动输入、后台皮肤目录读取、五类素材清单与搜索、自定义音符球/砖形状、两种默认配色、逐列独立形状/颜色/轨道色、50–100% 大小、上滚、1K–10K 多选导出、输出路径与名称。原版清单仅供浏览，未接入素材转换，界面明确提示。
- 实现实际 RGBA 纹理绘制、预览场地、按键测试、短键/长键、变速试玩、连击/血量/判定显示、练习 OSZ 输出；音频设备播放尚未集成。输入焦点丢失或编辑文本时停止试玩以防止卡键。生成的 OSK 使用主工程真实写入器。
- GUI CI 独立双平台构建和依赖树/大小审计；Linux 使用 Xvfb/Mesa 执行窗口级 smoke，实际生成自定义 OSK/练习 OSZ，渲染多个帧后自动关闭。Windows 仅构建，真实桌面渲染/中文输入需本机验收。仅上传合成样包/审计，不发布正式版本。
- 暂未复刻 Python GUI 全部控件/中文视觉、文件选择对话框、原版 DJMAX 动画预览、媒体和实际游戏素材导出。R10 构建、窗口测试和体积均待 CI 回执；GUI 候选与根项目的锁文件隔离。

## R09 实测回执

- CI 48851141135 四个实验任务均成功。原生 UnityFS + SerializedFile bridge Windows 227,840 B / Linux 424,408 B；独立纹理探针 Windows 198,656 B / Linux 416,240 B。与 R08 约 1.64/1.99 MB 的对象探针相比，避开第三方整包解析路径使链接器能移除更多未用实现。
- BC1、BC3、BC7、ASTC 4x4 的已知 RGBA、4x4 和裁边 3x2、短输入均通过。启用 alloc 修复的是上游构建问题，实际运行调用仍受我们的格式白名单约束。
- 证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48851141135

## R11 — 正式纹理像素核心、Sprite 几何、试听混音

- 主 Rust 库接入已验证的 texture2ddecoder 0.1.2（default-features=false，显式 alloc），只调用 BC1/BC3/BC7 和 ASTC LDR 4/5/6/8/10/12 方块入口；其他格式不无条件开启。加入 Alpha8/RGB24/RGBA32/ARGB32/BGRA32/RGB565/ARGB4444/RGBA4444 直接像素转换，mip0 长度、尺寸上限与 Unity 自底向上行顺序处理。
- Sprite 模块实现明确的裁剪坐标系、旋转/镜像、裁剪 atlas 恢复透明画布及 pivot/border 同步翻转；将旋转转换定义为显式几何变换，不先猜测真实 Unity packingRotation 映射。紧密网格、alpha split 和实际 atlas metadata 接入仍待完成。
- 音频模块迁移原 Python 试玩回调的合成 PCM 混音、饱和裁剪、活跃击键声与回调时钟估计。该模块不依赖系统设备；音频驱动/OGG解码仍待接入。设备测试不阻塞混音测试。
- 新增合成测试验证多格式像素、首级 mip、翻转、透明 atlas/pivot/border、混音叠加、回调时间与输入错误。依赖改变后本轮 CI 临时允许 Cargo 更新锁文件，必须取得新实际 Cargo.lock 后恢复 --locked；不能将该阶段视为完整发行。
- CI 尚待回执；R10 GUI 实际构建也须按结果补记。真实 Unity texture 格式清单、精确像素对照、Sprite packing/mesh、音视频和客户端仍待本机验收。

## R10 实测回执

- GUI CI 48851583750 双平台构建成功；Windows EXE 4,320,256 B，Linux ELF 6,382,368 B。Linux Xvfb/Mesa 窗口 smoke 成功（3帧更新、实际纹理创建、OSK/OSZ 样包）。Windows 仅 CLI --version/编译检查，不宣称真实桌面验收。GUI 此时未包含对象解析、音视频。
- 证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48851583750

## R11 实测回执（Linux）

- CI 48852209140 Linux 23 项测试成功；新增纹理/几何/混音模块尚未被 CLI 主路径调用，因此 ELF 817,648 B 不能作为加入全量纹理解码后的测量。已取得 CI 实际生成的根 Cargo.lock 并恢复 --locked。Windows 回执待补。
- 证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48852209140

## R12 — 有界资产图、TypeTree 与 Texture2D 像素连接

- 将实验解析器扩展为可复用 AssetStore：按调用方提供的 bundle 路径建立 CAB/资源索引；按需读取 SerializedFile、总缓存字节上限、对象 ID 与正向外部 fileID/PPtr 解析。只访问已登记 bundle 的内部条目，拒绝缺失/歧义 CAB，不能由游戏内字符串驱动任意文件读取。
- 严格 TypeTree 字段读取；可显式加载本地 TPK 类型库，不把未经审计的大型 TPK 直接附入发行包。真实 TPK 与剥离 MonoBehaviour 类型信息仍待验证。Texture2D 的宽高、格式、内联像素/流式资源与原生 decode_unity 连接。新增只读单对象 PNG 调试输出，拒绝覆盖已有文件。
- 生成独立非游戏的 v17 内嵌 TypeTree 跨 CAB fixture，CI 读取实际外部 PPtr、RGBA32 上下行、流式范围，调用真实 PNG 写入。实验依赖只启用 parser/core 和 PNG，不引入场景/模型/音频导出模块。
- 尚未完成 DJMAX Prefab 实际对象树/MonoBehaviour 字段到皮肤 Lane/Gear/Sprite 的适配、TPK 分发、正式 GUI 资产接入。R12 的编译、测试与体积等待 CI，不宣称真实游戏提取通过。

## R11 实测回执（双平台补齐）

- CI 48852209140 Windows/Linux 均通过 23 项合成测试及 OSK/OSZ smoke。R11 GUI CI 48852209124 两平台也通过，Linux 窗口 smoke 成功；新纹理模块尚未进入 GUI 资源渲染路径。

## R13 — 原版音符切片、动画及独立 OSK 转换核心

- 迁移 converter.py 的 resized、hold_images、align_hold_cap、note_sequence 和 note 模式重排：透明图、九切片的头/身/尾、圆形长键保留、seam 对齐、原动画去重及按 120 BPM 参考周期重采样、1K–10K 和 8B L/R 源映射。
- 新增 prepare_original_notes 与 original_note_skin：接收已提取的 Arc<Lane> 原始图像及动画，复用跨键位/配色结果，对所有头身尾和帧同步染色/尺寸变换，按现有 OSK writer 实际生成原版音符专用皮肤包；不混入自定义音符的 shape 规则。
- 纯合成测试覆盖切片分支、圆形 ribbon、seam、动画去重/帧数、模式重排、8K L/R、颜色与 OSK 文件集合。未增加第三方依赖。
- 本阶段已连接转换数据模型和 OSK，但真实 SteamNoteSource/MonoBehaviour、SpriteAtlas/Prefab、Gear、判定和音效等实际素材提取仍未完成；Pillow 边缘像素及 osu! 视觉验收待本机。CI 待回执。

## 验收状态

当前为 Rust 开发骨架、Steam/Addressables/UnityFS 读取、独立音符 OSK 写入和试玩逻辑；尚未完成 Unity 对象/纹理提取、完整游戏皮肤导出、GUI 或媒体播放；不得视为完整重写完成，亦不得将当前小体积开发二进制视为 10 MB 发行目标达标。

### R14 — CI compilation corrections

- R12's main CLI/GUI verification passed on both platforms, but its object-graph probe stopped at misplaced inner doc comments in the binary entry point. Corrected comment placement; the graph fixture itself still needs to run.
- R13's first build stopped at an `Arc<ImageBuffer>` passed directly to `imageops::resize`. Use the underlying image reference. No change to the sampling or export semantics.
- Re-run all affected CI jobs; do not count either previously failed job as a successful test.

### R14 observed CI results

- Core CI 48853532923: native (windows-latest) = success; native (ubuntu-22.04) = success.
- Unity and texture probes CI 48853532883: probe (windows-latest) = success; probe (ubuntu-22.04) = success; texture (ubuntu-22.04) = success; texture (windows-latest) = success.
- GUI CI 48853532705: gui (windows-latest) = in_progress; gui (ubuntu-22.04) = success.
- Linux core: 26 tests passed. Cross-CAB embedded TypeTree, PPtr, RGBA32 and resource-range fixture passed on Linux; the PNG writer produced a 1x2 image. Full probe ELF: 2,281,128 B.
- Windows probe log: PASS strict embedded TypeTree, external PPtr, RGBA32 Texture2D, resource range; build/unity-probe-audit/fixture-texture.png 1x2; 1929216 build/unity-probe-target/release/respect2mania-unity-probe.exe
- Fixture coverage does not establish real DJMAX SpriteAtlas, MonoBehaviour/stripped TypeTree, TPK or skin conversion parity. Do not use individual binary sizes as a final release size. R10 window-level GUI smoke covered synthetic assets only.
- Evidence: https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48853532923 ; https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48853532883 ; https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48853532705

## R15 — DJMAX 原版音符提取端到端开发路径

- 在独立 Unity 适配器内实现 catalog 中指定 bundle 的 AssetBundle.m_Container 定位、GameObject/Transform/RectTransform 层级、MonoBehaviour 的 MonoScript 类名和 SpriteRenderer 引用。
- 将 SteamNoteSource 的 4B/5B/6B/LR TrackIndex、短长键控制器、SpriteAnimator m_sprites 与已完成的原版音符切片、动画和 OSK writer 连接。PPtr 始终使用字段所属 CAB。共享 sprite/track 数据，按所选键数提取。
- Sprite 矩形提取支持 Texture2D、alpha texture、SpriteAtlas 映射、atlas tag 查找与 packed rotation；依据 UnityPy SpriteHelper 的底部坐标与最终垂直翻转约定。紧密网格/UV、无法识别的 render schema 不生成假图，明确失败并留待后续。
- 新增 --note-export <本机游戏或 aa> <目录音符名> <输出>，可选 TPK、键数、缩放、上滚和 8K L/R。仅原版音符，非完整皮肤，不写游戏目录。
- CI 生成自有的多 CAB Prefab + SteamNoteSource + SpriteRenderer + Texture2D fixture，并尝试真实生成 1K–10K OSK（合成，不包含游戏文件）。本轮尚无 CI 回执。真实游戏的 TypeTree/MonoBehaviour、SpriteAtlas 和客户端仍为待测，GUI 未接入原版导出。

## R16 — 原版音符 GUI 集成

- 将 R15 原版 note adapter 引入原生 glow 工作台。选中本机 catalog 音符后异步加载，仅按选择的源模式解析；支持显式选择本机 TPK 和 8B L/R；原版与自定义音符是独立状态。
- 原版加载失败时保留当前活动素材，明确报告失败；不以自定义音符冒充原图。选择成功后原生 preview 纹理和 OSK writer 使用同一组原图、轨道配色和缩放；不在 GUI 主线程读取整个资源包或写 OSK。
- GUI CI 加入 R15 非游戏 Prefab fixture 的窗口 smoke、纹理创建和实际 1K–10K 原版音符 OSK 输出；保持现有自定义测试。GUI 当前仅绘制原版音符基础帧，原版动画时序、Gear、其他组件和真实音视频待迁移。
- R15 Linux 端到端测试通过（CI 48861753592）；Windows 当时未终态。R16 新构建和窗口测试未确认，最终完整包体积不可由此前 GUI 数据替代。

## R17 — 最小化 miniaudio 设备回调

- 新建 rust-audio 独立库，复用 Rust PracticeMixer/AudioClock。固定 miniaudio 0.11.23 上游 commit f40cf03f80cdb7e741d43e53b7e706e8c1394bcf；构建前显式准备源码，Cargo 不自行联网下载 miniaudio，运行时不下载依赖。
- C shim 仅保留设备播放、格式转换及必要后端（Windows WASAPI，Linux PulseAudio/ALSA），关闭解码/编码、资源管理、node graph、engine、waveform/noise 和其他后端。测试 null 后端仅由独立 null-probe feature 编入，不计为真实声音设备通过；生产路径不允许默默回退到 null。
- Rust callback 实现有界 PCM 混音与按键声队列、原子回调时钟快照、音频状态错误上报、C 设备停止后回收 Rust state；CI 验证实际 callback/帧计数，不访问真实用户音频设备。
- 双平台分别构建并测量实际设备候选及 null 测试产物。尚未集成 GUI，真实硬件输出/延迟校准、OGG 试听及 FFmpeg 播放仍需后续实现和实测。
- R15 Windows/Linux 全部通过（48861753592）；R16 GUI 验证中。R17 CI 尚待回执。

## R18 — 原生 GUI 试玩音频接入

- R16 集成原版音符的 GUI 在 Windows/Linux 成功构建：Windows 6,125,568 B，Linux 8,351,320 B。Linux 真实窗口创建、原版合成 Prefab 纹理及 OSK/OSZ 输出通过（48862263004）。R17 Linux 播放候选 480,528 B，显式 null 测试 52 个回调，时钟 1010.1 ms（48862626795）；Windows 结果仍待核对。
- 默认 GUI 启用最小 miniaudio playback 后端。试玩时由回调时钟驱动谱面和判定，击中排队音效；选择静音模式时用 monotonic 时钟。设备失败停止并明确报错，用户可自行启用静音；不暗中使用 null 设备。
- 切换素材、键数、关闭试玩或窗口失焦均释放音频；切换音频选项时停止当前试玩。生产 GUI 不编入 null-probe。Linux CI 单独构建显式 audio-null-probe 测试变体，检查窗口内回调实际推进；不把 null 当作声卡验证。
- 本地构建 GUI 前准备并设置 MINIAUDIO_DIR；可选 --no-default-features 构建无声开发版。没有新增通用解码器。R18 CI 待回执，真实音频设备、延迟、音效及视频仍需实际接入/验收。

## R19 — 判定、Coolbomb 与连击字体导出

- 核心迁移静态判定六类映射、Coolbomb 帧对齐/空帧、60fps 采样与 SD/@2x 素材、关闭爆光的透明替代，以及 Combo 十个数字的共同基线/advance/overlap，写入现有 OSK 数据结构；无新增依赖。
- Unity 适配器增加实际 Prefab 路径匹配、SteamCoolbombController/Normal SpriteAnimator 引用读取、GroupTweener 绑定 TextMesh/Font/Material _MainTex 字形抽取。m_CharacterRects 的 UV、翻转、anchor、tracking 均按 Python 基准。
- --note-export 支持可选 --judgement / --coolbomb / --combo / --no-hit-explosions，按实际选择生成可用素材和 skin.ini；本阶段仍无 Gear/饰件、动态判定烘焙或完整游戏预览。原版 GUI 当前仍只导出音符。
- 合成测试覆盖图像与 OSK 配置；新增多 CAB 判定/Coolbomb fixture 并尝试端到端实际导出。Combo 图集 metadata 接入还未获得真实游戏或合成完整字体 Prefab 验证，单元测试只验证输出字形算法。CI 待回执。
- R17 Windows 最小播放候选 274,944 B，null 回调 52 次/1013.7 ms；双平台成功（48862626795）。R18 GUI 集成待回执。

## R20 — 组件混搭 GUI、共享导出选择与连击 Prefab 验证

- R18 GUI（48863065211）双平台通过，正常构建 Windows 6,225,408 B、Linux 8,470,736 B；Linux 自定义、原版音符及独立 null-audio 窗口 smoke 通过。不是实际硬件音频验收。R19 Linux 28 个核心测试和判定/Coolbomb 端到端合成 fixture 通过。
- 新增共享 Components 配置，使 CLI 和 GUI 使用同一资产提取、判定、Coolbomb/爆光、连击导出路径。GUI 可以独立选择/清除三类组件、切换爆光、与自定义或原版音符混搭，后台读取真实所选素材；现阶段额外组件只在导出时解析，预览明确不显示它们。
- 新增合成 GroupTweener + TextMesh + Font + Material + Texture2D 多 CAB 连击 Prefab：验证10个数字、UV、翻转和实际 OSK 字体文件。CI 待回执。未使用或分发游戏资产。
- 尚未实现 Gear/饰件、完整原版动画预览、动态判定烘焙、原版媒体、紧密 Sprite mesh 与最终发行封装；实际 DJMAX/TPK/声卡/客户端仍按 LOCAL 清单验收。

## R20 实测回执

- CI 48864026546: native (windows-latest) = success；native (ubuntu-22.04) = success。https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48864026546
  - native (windows-latest): 620544 target/release/respect2mania.exe
  - native (ubuntu-22.04): 817648 target/release/respect2mania
- CI 48864026709: probe (windows-latest) = success；texture (ubuntu-22.04) = success；probe (ubuntu-22.04) = success；texture (windows-latest) = success。https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48864026709
  - probe (windows-latest): PASS strict embedded TypeTree, external PPtr, RGBA32 Texture2D, resource range；PASS AssetBundle container, GameObject hierarchy, MonoScript, original lanes and OSK；PASS Prefab judgment and Coolbomb animation extraction and OSK；PASS bound TextMesh, Font, Material, UV crop, flipped glyph and combo OSK；2378240 build/unity-probe-target/release/respect2mania-unity-probe.exe
  - texture (ubuntu-22.04): 416240 build/texture-probe-target/release/respect2mania-texture-probe
  - probe (ubuntu-22.04): PASS strict embedded TypeTree, external PPtr, RGBA32 Texture2D, resource range；PASS AssetBundle container, GameObject hierarchy, MonoScript, original lanes and OSK；PASS Prefab judgment and Coolbomb animation extraction and OSK；PASS bound TextMesh, Font, Material, UV crop, flipped glyph and combo OSK；2727912 build/unity-probe-target/release/respect2mania-unity-probe
  - texture (windows-latest): 198656 build/texture-probe-target/release/respect2mania-texture-probe.exe
- CI 48864026571: gui (windows-latest) = in_progress；gui (ubuntu-22.04) = in_progress。https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48864026571
- R19 两平台 28 项核心测试、原版音符、静态判定、Coolbomb 合成资产图均通过（48863528633 / 48863528548）。R20 已观察到 Linux 28 项核心测试及完整连击字体 Prefab 验证成功；其他结果以本次回执为准。合成素材不替代真实游戏，字体包、客户端动画、真实声卡、视频和最终发行大小仍待验收。

## R22 — Gear 基础转换与坐标核心

- R20 GUI CI 48864026571 最终成功，正常构建 Windows 6,304,768 B / Linux 8,542,224 B，Linux 自定义、原版音符与独立 null 音频窗口 smoke 均通过。仅为开发二进制。
- 迁移 Unity 2D 仿射变换、Quaternion Z 旋转、Sprite pivot 世界包围盒、1K–10K / 8B LR Gear 源轨道映射。区分缺失按键、明确无 cap 的透明按键、idle/down 与原坐标。
- 迁移原版背景平均色、轨道暗化（用户逐列配色仍优先）、hit line SD/@2x、按键原坐标投影、共享 beam 纹理与逐列 tint、缺失/关闭光效透明替代、紧凑血条 strip 与 scorebar-colour/bg 输出。遵循 converter.py 的固定 HitPosition、LEGACY_SCALE 与 fallback。原生血条 HUD/饰件布局和完整原版动态效果仍未实现。
- 新增 Gear 转换核心的合成测试：世界坐标、轨道映射、按键投影、光效、血条和 OSK 字段/文件；不引入新依赖。本轮 CI 待回执，真实 Prefab 提取和实机客户端尚待验证。

## R23 — Gear Prefab 资产提取

- 接入 SteamGearButtonsController m_trackButtons；按真实 source 模式、TrackID 解析 idle/down/beam，保留已记录 capless 与缺失轨道差异。SpriteRenderer 的世界坐标通过 Transform 父链合成，支持 pivot、renderer size、镜像、Sprite 图集路径。
- 读取原版 JudgmentLine、BgPanel/BG 色彩、SteamGearControllerV2 → HP → progress bar → SpriteRenderer 血条，提取颜色和素材；源血条位置及动画反馈尚未接入最终 HUD。
- 复用核心 gear::apply_gear。新增 --expect-gear 端到端合成 Prefab 测试，验证按键状态、原坐标、beam、判定线、血条及 1K–10K OSK 文件和配置。新增 fixture 不含游戏资产。R23 CI 待回执。
- 未引入新依赖；GUI/CLI 的实际 Gear 选择、侧/底饰件及原生 HUD 待下一阶段。真实 DJMAX 资源兼容性须按本机清单验收。

## R24 — Gear 组件选择与首次编译修复

- 修正 R22 首次 CI 的 E0502 借用错误（先由输入图像取得宽度，再写入 canvas），不是更改 Gear 算法。R22 初次 core/GUI CI 48930923651 / 48930923654 失败；不能算作测试通过。
- Gear 加入共享 Components，CLI --gear / --no-stage-lights，允许 NoteCustom 或原版音符与 Gear、判定、Coolbomb、连击混搭。GUI 选择/清除 Gear，独立舞台光效开关，并按原版 note 的固定 8B LR 配置保持 Gear 映射一致；自定义音符使用当前 LR 开关。
- 真实输出与 Gear 基础素材提取一致；Gear 暂只在导出路径生效，动态饰件、源位置血条 HUD 和 Gear 的完整预览仍未迁移。R24 CI 待回执；没有新增 runtime 依赖。

## R25 — 紧密 Sprite 网格像素核心

- 实现 Unity 2019+ 顶点流（16-byte stream alignment、按 channel/stride/offset）、Float32/Float16 与必要整数归一化、16-bit sprite index buffer 和 submesh 的 triangles/triangle strip/quads/baseVertex。
- 以 Sprite 本地平面坐标、pixels-per-unit、UV 重建透明 RGBA；支持无 UV 时的网格 polygon mask。拒绝非法/退化/超预算或非平面几何，不以未经裁切的图集矩形冒充紧密 Sprite。使用已有 image，不引入通用 Mesh 或 3D 引擎。
- 新增多 stream、半精度、截断/越界、UV 三角形与透明 mask 的合成测试。此阶段为像素核心；下一阶段接入 SpriteRenderData/TypeTree。Qt/Pillow 三角边界像素的实机差分仍待测，CI 待回执。

## R24 实测回执

- CI 48931257252 双平台 32 项核心测试通过。48931257265 双平台 Gear Prefab、原版音符、判定/Coolbomb、Combo、纹理全部通过；Gear 已实际生成合成 OSK 并检查按键、光效、血条和 HitPosition。
- R24 GUI CI 48931257242 双平台成功，Windows 6,401,536 B / Linux 8,627,536 B，Linux 窗口与原版音符/null-audio smoke 成功。此时尚未集成紧密 Sprite 网格、饰件及视频。
- 证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48931257265 ；https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48931257242

## R26 — 紧密 Sprite TypeTree 连接

- R25 现代 mesh 解析接入实际 SpriteRenderData m_VertexData/m_Channels/m_DataSize/m_IndexBuffer/m_SubMeshes；依据 SerializedFile 的 Unity 版本及 endian 确定支持范围，沿用完整 atlas 和原版 UV/透明 mask 路径。
- 新增 4x4 非对称纹理的紧密 Sprite fixture，使用两路 vertex stream、Float32 position、Float16 UV 与 16 位索引；通过真实 Sprite 适配器尝试输出 PNG 并核验透明区域。没有新依赖。
- 旧 Unity 格式、非平面/特殊顶点布局和真实 SpriteAtlas/UV 的逐像素对照仍需实测；R26 CI 待回执。

## R27 — 原生二维 Sprite 合成器

- 新增不依赖 Qt/wgpu 的 CPU 合成器，供 Gear 左/右/底饰件、源预览和动态判定烘焙复用。以 Unity 世界坐标与 authored pivot、仿射逆变换计算像素，使用 premultiplied RGBA 双线性采样、颜色 tint、alpha、稳定排序、SourceOver/Plus 混合。
- 支持九切片边框、裁剪底部、与 viewport 对齐的正/反遮罩；按层包围盒限制 raster 工作及画布预算。未引入额外图像/3D/GUI 库。
- 新增坐标/旋转、透明边缘、颜色叠加、九切片及遮罩测试。此模块是可用渲染基础，不代表所有 DJMAX shader、AnimationClip 或真实饰件提取已经完成。R27 CI 待回执。

## R28 — 饰件分类、参考节拍循环与有界 PNG 烘焙

- R26 Unity/texture probes 48931685364 双平台全通过，实际通过 SpriteRenderData 的两个 vertex stream、索引与 UV 路径生成紧密 Sprite PNG；核心测试 48931685374 双平台成功。R27 Linux 38 项核心测试通过，Windows 最终回执待补。
- 迁移 source_decoration_slot 的路径、控件排除和世界坐标判定；原版左右/底部区域使用 120 BPM 参考周期。按最长循环与 60 秒预算选择共同周期，拟合各动画循环，遵循 Python 20fps / 180 frame / 长循环至少 6fps 取样政策。
- 调用 R27 合成器烘焙静态/自动循环 SpriteAnimator 和节拍透明度。逐帧编码 PNG，按相同帧状态共享 Arc，记录 alpha bounds、源 viewport、左右 overlap 和密度，避免将整个舞台动画解压保留在 RAM。
- Skin writer 增加可共享的预编码 PNG 流，保持 Stored ZIP 和路径/重名检查；不增加依赖。新增合成分类、循环、动态帧、透明度和预编码 ZIP 测试。此阶段未接入实际 Gear SpriteAnimator 字段和 StageBottom 叠加；完整 AnimationClip/Shader/Mask 绑定仍待实现。

## R29 — StageLeft/Right/Bottom 编排与原版按键接缝

- 迁移 authored side width / overlap、窄轨道 inset、底部饰件 padding、上下滚 wrap 和 StageBottom 前景合成；公共循环按照 R28 周期拟合与 60fps 素材重采样。静态侧边用 StageLeft/Right，重叠或启用侧边动画时与 footer 合成 StageBottom。
- 保留 2x/普通 PNG、原版 side 动画额外文件、相同布局与帧的 Arc 复用；单层只解码当前 PNG，受压缩帧预算限制。保留第一帧 key backdrop，按列裁切投影到按键图，并在前景中移除按键/判定线区域，避免覆盖；Gear 源 scale 随最底饰件修正。
- 修复 R28 still 模式不应保留首个可见帧之前的透明帧。新增 Stage 布局测试（合成：左右/底、窄轨道、上下滚、动画和接缝）。无新增依赖。此阶段仍需 Unity 真实饰件/动画绑定，未宣称所有原版动态效果兼容。CI 待回执。

## R25–R30 实测与中断回执

- R25/R26 core 48931546508 / 48931685374 双平台成功；Unity probes 48931685364 双平台紧密 Sprite 顶点流、索引、UV 重建与 PNG 输出成功。真实资源的网格布局、TPK 和像素差分仍待本机验收。
- R27 core 48931851359 双平台 38 项成功，GUI 48931851332 成功；R28 core 48932135909 双平台 41 项成功，Unity 48932135997 与 GUI 48932135892 成功。
- R29 core 48932399956 失败：stage_layout 的动画 fixture 使用两个 60fps 源帧，20fps 烘焙只采样一次，无法满足多帧断言。R29 Unity 48932399945 与 GUI 48932399980 最终成功。
- R30 08ea2798500fec888e20cc658442d2683d611ed6fad39bbd5f4048df9f8245f0 仅修正测试 fixture 的动画帧率为 20fps；没有改变生产采样。新 core CI 48932879921 正在运行，不能提前宣称通过。
- 实际 Gear idle SpriteAnimator/beat-opacity/slot 绑定、CLI/GUI 饰件选项与端到端 prefab fixture 的后续整合未成功提交（本轮工具调用额度限制）；不得将 R28/R29 通用烘焙/布局核心当作原版饰件已完成。继续开发时先确认 R30 CI，再分批提交真实绑定与测试。
- main 不合并，未发布发行包；目前合成 fixture 和开发二进制并非实际 DJMAX 或最终 <=10,000,000 B 包体验收。
- Evidence: https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48931685364 ; https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48932135909 ; https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48932399956 ; https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48932879921

## R30–R44 — Gear 饰件、原位血条与原版音效

- R30 core 48932879921 Windows/Linux 各 43 项测试通过，修复上轮动画 fixture 的采样断言。
- R31 dd7c9de0：真实 Prefab 父链、按钮/背景/血条控制排除、SpriteRenderer 颜色/排序/变换、材质 Additive、自动 SpriteAnimator/beat-rate/beat-alpha 接入。Legacy AnimationClip 和特殊 variant 尚未迁移，提示使用 idle pose。
- R32 92534304：非游戏 Gear 带循环侧饰件和底部、重叠区域的合成 Prefab → 烘焙 → OSK 验证双平台成功（48946567697）。R33 c615b491：CLI/GUI idle decorations / animate sides 可选导出及可见警告；双平台 GUI/核心/Unity probes 均通过。
- R34 0474cd44 / R35 ece5a070：SpriteMask class 331、alpha cutoff、排序 back < order <= front、inside/outside、静态 viewport mask 缓存与多 CAB 合成遮罩。双平台 core/Unity/GUI 验证通过；动态 mask 的变换仍需 Legacy Clip 绑定。
- R36 8711eb0d：旋转原版血条几何、HUD JSON、上下滚 wrap、普通/HD scorebar，匹配原位条件失败时使用 compact fallback。core、Unity、GUI 双平台成功。R37 2cb94db1 / R38 46b1985b：每个左/右/底饰件可 Follow/Off/指定 Gear，无基础 Gear 时也可独立饰件；原位血条必须匹配来源，CLI --compact-health/GUI 原位 HUD 开关；合成真实 TypeTree/旋转血条导出并由 Python JSON 验证，48947321646 双平台成功，核心/GUI 亦成功。R38 GUI Windows 6,672,384 B / Linux 8,870,320 B。
- R39 00823dd7 / R40 1b48cecc / R41 ed70ec6e：本机 Packs 中 Fever/Clear TextAsset 索引、raw script 字节读取、预设默认排序与 perfectplay 映射，CLI --list-sounds / --fever-sound / --clear-sound、GUI 异步扫描/选择，显式 TPK 共享；OSK 原样附加 respect2mania/sounds/*.ogg。合成非 UTF8 Ogg-signature payload 的原字节验证 48947803840 两平台成功（该 fixture 不是可解码音频）。R41 GUI 48947803878 Windows 6,763,520 B / Linux 8,954,192 B，窗口/原版音符/null callback smoke 通过。
- R42 a17c416f：使用此前固定 miniaudio commit 的 extras/stb_vorbis.c，关闭 stdio/pushdata，仅使用内存 pull 解码，限制输入/PCM 内存，mono/stereo 源采样率，复用 native device callback，保留原 practice。没有新增 Rust crate，C 解码器功能明确纳入后续许可审计。R43 151bdd85：独立生成两声道无版权合成音频并以 SHA-256 校验，48948374741 Windows/Linux 实际解码 8000 Hz / 2ch / 2000 frames，null clip 14 callbacks / 254.1ms、250.1ms；独立生产音频 probe 315,392 B / 515,832 B。真实硬件仍未验证。
- R44 b92ba383：GUI 原版声效逐 event Play / Stop，后台解码，实际设备输出和错误/结束状态，试听与试玩互斥；core CI 48948477357 双平台 46 项通过。最新 GUI CI 48948477354 observed:
  - gui (windows-latest): success; 6826496 build/gui-target/release/respect2mania-gui.exe
  - gui (ubuntu-22.04): success; 9004344 build/gui-target/release/respect2mania-gui；pass: native window, three update frames, preview textures, custom OSK and practice OSZ；pass: original prefab, native GUI preview textures, original OSK and synthetic practice OSZ；pass: native window, three update frames, preview textures, custom OSK and practice OSZ；pass: explicitly compiled null-audio test, callback clock advanced (not real playback)；pass: explicitly compiled null-audio test, callback clock advanced (not real playback)
- 本轮未改变 main、不发布正式发行。真实 DJMAX 资源、TPK/剥离脚本、Shader 特例、实际声卡、osu!stable/lazer、本机中文/输入性能仍未验收。尚未实现完整 Legacy AnimationClip/动态遮罩与事件、原版完整预览/动态判定及共用 HUD、视频媒体读取与 FFmpeg 集成、最终离线发行封装和总包 <=10,000,000 B 目标。现有 GUI 大小不是最终发行包大小。
- 核心证据：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48948477357
- Gear/Mask/HUD：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48947321646
- Ogg Pack 原字节：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48947803840
- 实际 Vorbis decode/null callback：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48948374741
- 最新 GUI：https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/48948477354
