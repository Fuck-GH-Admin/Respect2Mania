# Rust 重构本机验收记录

本机真实资源/客户端测试与开发 CI 分离。未实际执行的项目不得标记通过。使用合法安装的本地 DJMAX，只读游戏资源；不提交或上传商业游戏文件。人工验收不阻塞不依赖游戏数据的开发。

| ID | 范围 | 当前状态 / 复验方式 |
| --- | --- | --- |
| LOCAL-01 | Windows/Linux Steam 自动发现 | Linux 原生 Steam、实际安装的 Flatpak 和 Snap Steam、Windows 普通账号的 Steam 注册表与外部库目录均已通过。旧 Debian 的目录布局用隔离数据目录和本机游戏素材复核。实际 Windows Steam 客户端安装待测 |
| LOCAL-02 | 真实 catalog.bin v2 皮肤枚举 | 本机五类视觉组件和 Fever、Clear 音效列表均与 Python 基准逐项一致 |
| LOCAL-03 | UnityFS 真实 bundle 目录和跨块随机读取 | 本机 20 个普通 UnityFS 包逐项通过。已知共用占位头的 110 个曲目容器另见文末 |
| LOCAL-04 | SerializedFile、TypeTree/TPK、PPtr 与纹理 | 原版音符、特效、字体和实际 TPK v2 已验证。68 张真实紧密网格 Sprite 对照见文末。本机抽查的 Windows 游戏资源未发现 ASTC，ASTC 有合成样本测试 |
| LOCAL-05 | 视频和音频 | Linux 已验证实际 BGA、失败视频和原版 Ogg 的预览及示范谱联动。Windows 已验证 BGA、失败视频解码和原版 Ogg 导出。双平台 miniaudio null 回调通过。物理设备延迟待验收 |
| LOCAL-06 | OSK 与客户端兼容 | 本机 425 套游戏组件逐套通过 1K–10K 导出和归档校验。Linux 隔离客户端已实测下落和上滚。Windows 客户端结果及超大归档的复测范围见文末 |
| LOCAL-07 | GUI 和性能 | Linux 和 Windows 完整工作台已实测启动及预览。原版演出的开场、失败、通关与结算已有本机记录。Linux 已在 X11 和 Sway Wayland 验证用户中文字体、Fcitx5 拼音和中文文件名导出。Windows 10 普通账号已验证微软拼音输入和中文文件名导出。其他 Wayland 合成器和硬件后端继续验收 |
| LOCAL-08 | 发行候选 | Ubuntu 24.04 AppImage 与 Windows x64 EXE 均在 10,000,000 字节以内，已离线启动并导出真实皮肤。正式发行需完成客户端验收 |

不得用上述表格中的“待测”作为停止实现其他独立模块的理由。记录每次实际测试的版本、命令、平台、结果和证据链接，敏感路径按需脱敏。

## 可立即在本机使用的开发命令

无需实际游戏素材即可运行：`cargo run --release --locked -- --custom-demo custom.osk --note-scale 70` 和 `cargo run --release --locked -- --practice-demo 5 practice.osz`。在 osu! 导入两个合成样包，检查布局、长键与变速。此项是本机验收入口，不要求现在执行。

R10 GUI：`cargo +1.99.0 run --release --manifest-path rust-gui/Cargo.toml`（在其依赖解析/构建通过后使用）。先验证窗口、键盘、中文路径/字体、Wayland/X11 与 Windows；仅自定义音符和目录浏览，不是完整游戏转换器。

### R15 原版音符开发验收（待 CI 确认后执行）

`cargo +1.99.0 run --release --manifest-path experiments/unity-probe/Cargo.toml -- --note-export "<游戏目录>" NoteTradition "<本地输出.osk>" --modes 1,4,5,6,8,10`

如遇缺失类型树，使用与本地 Unity 版本匹配、合法来源的类型库并指定 `--tpk "<本地类型库路径>"`。禁止上传游戏资产；错误报告只记录对象类别/字段与版本。该入口仅验证原版音符提取与输出，不代表 Gear/判定/Coolbomb/连击或全量预览完成。紧密网格等不支持的 Sprite 类型必须明确失败，不允许以猜测替代。

### R17 声音设备（待双平台 CI 确认）

先运行 `bash packaging/rust/prepare-miniaudio.sh`，按其输出设置 MINIAUDIO_DIR，再运行 `cargo +1.99.0 run --release --manifest-path rust-audio/Cargo.toml -- --probe`。正常模式会实际向当前默认播放设备输出短暂合成节拍/击键声并检查 callback。Linux 无需主动访问音频输入；Windows 使用 WASAPI，Linux PulseAudio/ALSA。null 测试不证明真实声卡、延迟或可听输出。仅合成音频，不上传游戏声音。

### R18 GUI 默认包含实际音频设备

正常开发 GUI 构建需先执行 `bash packaging/rust/prepare-miniaudio.sh`，设置输出的 MINIAUDIO_DIR，再运行 `cargo +1.99.0 run --release --manifest-path rust-gui/Cargo.toml`。不准备 miniaudio 时可用 `--no-default-features` 运行静音开发版。验证音频开启/关闭、无设备报错、窗口失焦停止、实际键盘与节拍延迟；Linux null CI 仅为合成调度测试。

### R19–R20 组合导出（待相关 CI 通过）

原版音符开发 CLI 可追加 `--judgement JudgementPixelArt --coolbomb CoolbombTradition --combo ComboDefault`；支持 `--no-hit-explosions`。GUI 可以独立选择原版/自定义音符与上述三类组件并输出 OSK。检查 osu! 判定静态图、Coolbomb 动画透明帧和连击十个字形及 overlap。额外组件尚不绘制在工作台预览；缺失素材或不支持的 Sprite/类型树必须明确报告。不要把合成图集测试标为真实游戏验收。

## 当前优先级（R20）

不要求用户现在进行人工测试。先完成 Gear/饰件、完整 Sprite 网格、动画预览、视频解码/播放及原版音效；其后补足实际资源差分、客户端对照与发行封装。每个实机结果必须记录实际构建 commit、命令、平台与可复核输出。

### R22–R24 基础 Gear 验收（待本阶段 CI 通过）

原版导出 CLI 可增加 `--gear GearBus`，可指定 `--no-stage-lights`。也可使用 NoteCustom 作为音符名称。GUI 中选择 Gear 后加入混搭导出。检查真实按键图/按压图、轨道光效、判定线、颜色、默认位置血条和 1–10K（8B LR 单测）。当前 Gear 只参与导出，不代表左右/底部动态饰件、原生血条 HUD 或完整预览通过。禁止以缺失的原图输出冒充成功。

## R44 本机验收补充（仍未执行）

- Gear/Sprite：1K–10K/8B LR 的按键、舞台光效、原版轨道、遮罩、左右与底部动画、上下滚、轨道接缝；核对实际紧密 Sprite 的 UV/颜色/透明度及旧 Unity schema。CLI --decorations / --animate-sides、--left/--right/--bottom follow|none|GearName、--compact-health；GUI 同等选择。原位血条需与来源匹配，并在 osu!lazer 检查 MainHUDComponents.json，在 stable 核对 fallback。所有 real-game 资源只在本机。
- 音效：--list-sounds "<Data/Packs>" [--tpk "<schema>"]，CLI --fever-sound / --clear-sound 或 GUI Scan local sound packs，逐 event 试听、停止、试玩互斥、切换安装后无旧素材；对照原包 Ogg SHA-256 及实际声卡的左右声道、音量、采样率和延迟。CI 非 UTF8 payload 证明原字节传输，真实合成 Vorbis 证明解码和空设备回调，不证明真实声卡。
- 剩余开发不受本机验收阻塞：Legacy AnimationClip 和动态 Shader/Mask、角色/歌曲 variant、完整原版实时预览/动态判定/HUD、FFmpeg 视频及原版失败媒体、统一离线发行。10 MB 需计入完整包所有运行时文件、必要 TPK/字体和许可证，不能只计 GUI ELF/EXE。

## Linux 真实资源与导出预览复测

Rust `--list` 与 Python 基准按原顺序逐项一致。实际目录包含 85 套音符、92 套 Gear、26 套判定、85 套 Coolbomb、29 套连击。用本机 Steam 安装的嵌入 TypeTree 生成 Bus／Summer 4K、Arcaea／Tradition 1K–10K 和 EXTENSION 2／Summer 4K、8K 上滚样包。样包包含相应 Gear、饰件、判定、Coolbomb 和连击素材。资源和输出留在本机 `test-results/rust-local/`。

- 大图集按 Sprite 区域读取压缩块，保留下沿坐标、镜像和紧密网格的图集 UV。常规整张纹理解码仍有独立的像素上限。内置的真实 TypeTree 足够处理已验证样本。可选外部 TPK 的解析器当前仍只支持 v1。
- `main` 的 `a4b20d8` 是这批 4K 键帽和 stable 血条的 Python 基准。Rust 继续使用各列 54 单位的宽度和 `HitPosition: 335`，将 4K 待机键帽与按下帧对准轨道键光。`--legacy-health` 与原有 `--compact-health` 导出右下血条，保留底槽和填充图的对齐。
- 原生 Linux 预览复用了导出行配置，显示左右和底部饰件的第一帧、按键状态、按住时的键光、判定线与实时血条。试玩用皮肤的 `HitPosition` 计算音符位置，落键用前缘对线。Bus 通过 GUI 真实资源预览，原位／stable 血条可切换。原版演出预览、动效烘焙、BGA／失败视频、完整界面和两种 osu! 客户端的全量回归仍在迁移。
- 85 套音符与 90 套 Gear 的 1K–10K 样包通过 ZIP 和字段检查。Dreamit 和 Toktoktok 的十键数组合达到 250 秒测试时限，两套的 4K 包均通过检查。PixelArt 的十键数组合约 5.16 GB，完整包的体积和长循环保留仍需继续核对。
- 开发构建使用 Rust 1.99.0 和仓库固定的 miniaudio。用 `bash packaging/rust/prepare-miniaudio.sh` 准备后，设置 `MINIAUDIO_DIR` 并运行 `cargo +1.99.0 build --release --locked --manifest-path rust-gui/Cargo.toml`。Linux 窗口、合成原版音符、OSK 及试玩谱 smoke 均通过。桌面二进制也支持 `--note-export` 在终端执行相同的配置导出。10 MB 终包目标仍按 EXE 和 AppImage 分别验收。

### Gear 的 Unity 待机动画

Rust 读取 `AnimationClip` 的父子变换、颜色和透明度、尺寸与显隐曲线。导出时按来源循环、往返或节拍采样，也更新随场景移动的 SpriteMask。未循环的自动片段取结束姿势。Gear 的左饰、右饰和底饰可分别选来源。侧饰按导出开关播放，底饰会按其素材周期播放。节拍采用 Python 版已有的 120 BPM 参考值，写入 `.osk` 的舞台序列仍按 60 帧每秒排列。

- 同一份本地安装下，92 套 Gear 的 4K 静帧导出预览素材生成全部通过。实际素材收录了 347 个自动或随节拍播放的片段。两条回归测试分别检查移动遮罩在父节点坐标上的往返，以及受父节点显隐影响的后代是否按关键帧切换。
- 用 Python 基准复核 Bus 左右的 130 帧时长和底部的 240 帧时长。Rust 的 Bus／Summer 4K 默认导出保留 240 帧底饰，抽样图中可见车窗里的角色姿势切换。Arcaea 和 EXTENSION 2 的待机导出合成画面在两份实现中均可收敛为静帧。该对照验证播放周期和选定画面，像素逐点对照尚待完成。
- Bus／Summer 的 4K、5K、6K 开启侧饰后共用一个 3120 帧的舞台序列，其中 299 张画面不同。1K、2K、4K 分别需要不同布局。开启侧饰后的实测样包约 1.57 GB，其中两套布局自动使用普通分辨率，三套布局均保留全部 3120 帧。使用已有 Python 版的约 2 GiB 阈值触发降级，长动画仍可能生成较大的 `.osk`。
- 当前 Linux 开发版通过核心 52 项测试、Unity 适配器测试和 GUI smoke。隔离的 osu!lazer 2026.804.2.0 成功导入 Bus／Summer 4K 样包。实际打歌中的帧时序、osu!stable、Windows 和终包大小仍需验收。

本机证据位于 `test-results/rust-legacy-animation/`，包括目录抽查、Python 动画周期、帧图、隔离客户端导入记录与 `.osk`。该阶段的工作台预览仅抽取代表帧。实时原版预览、随游玩触发的 Fever／判定变化、角色或歌曲换图和媒体流程继续迁移。

### Rust 工作台的 OSK 舞台动画

工作台先显示已选 Gear 和饰件的代表帧，后台沿用同一份已解析素材准备完整的动画。工作台和 `.osk` 共用舞台投影、判定线留空和按键底图裁切。动画就绪后按相同的 60 帧每秒序列选帧。试打时使用谱面时钟。切换选择、键数或滚动方向会取消旧预览任务。工作台只上传当前画面，预览阶段没有 `.osk` 写入和重复的高清／普通分辨率动画输出。

- Linux 合成样本逐帧比对了 4K 下落和 3K 上滚的预览像素与 `.osk` 像素，同时验证侧饰开关及循环回到首帧。取消信号能中断正在准备的饰件。
- 本机用 Bus 验证了 4K 下落的底饰动画和静止侧饰，切换到 Arcaea 后旧 Bus 的任务未覆盖当前画面。再切换到 Bus 的 5K 上滚，静音试打期间确认动画和音符同时推进。截图与验证日志留在 `test-results/rust-stage-preview/`。
- 重构前后的 Bus／Summer 4K `.osk` 共 1019 个条目，名称、字节数和 CRC 全部一致。启动和原版音符合成样本的 GUI smoke 也通过。

长周期 Gear 在代表帧出现后仍需完成源帧准备。例如本轮测得 Boom 代表帧约 1.4 秒，动态素材就绪约 65 秒。该验证覆盖工作台的 OSK 预览。DJMAX 原版演出预览、游戏媒体、实际 osu! 游玩和双平台发行继续迁移。

首次全库动态预览回归中，91 套 Gear 通过，S19 的左饰在保存第二份裁切帧时达到内存上限。侧饰现在只保存源帧，取帧时再执行同样的裁切、缩放和补边。S19 重测通过，约 1 秒显示代表帧，约 76 秒准备好动态素材。调整前后的 Bus／Summer 4K 样包再次通过全部 1019 个归档条目的字节数及 CRC 对照。

S19 的完整侧饰动态导出随后也通过。过大的舞台前景会降为普通分辨率，并在导出日志中提示。S19 4K 样包含连续的 3232 帧，播放仍为 60 帧每秒。整个 `.osk` 为 1,609,228,338 字节，3763 个归档条目均通过 CRC 检查。本轮录得导出约 264 秒，峰值 RSS 约 1.31 GiB。长周期大动画仍需要性能优化。

Rust 工作台也读取导出使用的原版音符帧。短键与长键两端按 60 帧每秒选帧，长键键身在试打时从按住的时刻开始按 30 毫秒一帧推进。Linux 用 S16 4K 验证了短键画面变化和持续按住长键时的键身画面变化。截图保存在同一验证目录。

### 实际安装中的音效和视频

- 音效定位已改为查找 `StreamingAssets/Packs`，与 `aa` 同级。Rust 与 Python 在本机枚举一致，包含 70 套 Fever 音效及 38 套 Clear 音效。导出的默认 `fever_start`、`maxcombo` 和 `perfect` 三个 Ogg 文件与原素材逐字节相同。
- 读取并检查了实际游戏使用的 `glory day` 背景片段和失败动画。本机素材分别为 WebM／VP8（480×272，约 10 秒）和 MP4／H.264（1920×1080，约 22 秒）。应用现有裁剪配置生成的 Linux FFmpeg 共享库可解码两段视频，跳回开头后也能输出 RGBA。四个动态库剥离后合计 3,110,480 字节。媒体工作台播放和终包大小仍需验收。

媒体证据位于本机 `test-results/rust-media/`。探针使用 Python 基准读出的实际游戏样本，文件仅留在本机。Windows 构建及播放仍需验证。

Rust 开发工作台的 `video` 功能已接入两段实际游戏视频。工作台直接从本地 Steam 安装包查找和读取 VideoClip。对于约 547 MB 的 BGA CAB，只读其元数据和目标对象范围。两段视频读取的字节与 Python 基准一致。解码器使用内存输入，在后台按视频的时间戳取帧。Linux 验证了播放、暂停、拖动进度条、切换片段以及返回皮肤预览。Rust 测试同时检查了前寻、回寻和输出的 RGBA 画面。

本机开发构建使用 `packaging/rust/ffmpeg-minimal-linux.sh` 准备裁剪后的共享库。设置 `FFMPEG_DIR` 为其安装前缀 `build/ffmpeg-probe/install`，保留原有 `MINIAUDIO_DIR`，以 `cargo +1.99.0 build --release --locked --features video --manifest-path rust-gui/Cargo.toml` 编译。Linux 开发启动时在 `LD_LIBRARY_PATH` 中加入 FFmpeg 安装前缀的 `lib`。`cc` 构建 C 接口，应用通过 Rust 管理所有权、时钟和界面，视频解码使用锁定版本的四个共享库。

启用音频的开发版直接从本地游戏包读取失败音效与配乐。两段 Ogg 与 Python 读出的原文件逐字节一致。失败音效从片头播放一次，配乐循环。视频跟随 44.1 kHz 双声道的音频时间轴。静音或输出设备不可用时，画面使用本机计时继续播放。

在 Linux 上向隔离的 PipeWire 测试输出播放实际素材。监视器录到片头混音、暂停时 1.5 秒的静音，以及拖到 15.5 秒后恢复的配乐。恢复片段与原曲 15.55 秒处的波形吻合。截图和结果在本机 `test-results/rust-failure/`。此处验证到系统音频流，物理输出延迟、原版打歌场景联动及发行包继续验收。

### OSK 试玩的光效和连击

Linux 工作台从导出预览所用的皮肤数据读取 `LightingN`、`LightingL` 和连击字体。短键爆光和长键光按 osu!mania 的遗留皮肤动画规则显示在判定线上。连击数字沿用 `ComboPosition` 和 `ComboOverlap`，上滚时对称定位。连续漏键时，已经开始的断连动画保留首次断连的时间。

本机用 Tradition 爆光和 RESPECT 字形验证了 4K 短键、长键、断连，以及 Bus 上滚时的键位定位和爆光开关。关闭爆光后，轨道键光和连击数字仍可见。实际 Summer 音符的开关两份样包覆盖 1K–10K，均通过 ZIP CRC、十个键数配置和连击字形检查。开启爆光的两种光效各有 17 帧高清图，关闭后写入透明图。隔离的 osu!lazer 2026.804.2.0 成功导入启用爆光的样包和对照练习谱。工作台截图、样包和测试日志保存在 `test-results/rust-practice-effects/`。实际 osu! 客户端打歌的综合对照仍待验收。

### DJMAX 原版 Gear 预览

在工作台选择 Gear 后，进入 `DJMAX Gear preview` 可切换 4B、5B、6B 和 8B。画面采样 Unity Prefab 中的世界坐标、排序、遮罩、判定线、按键、边饰、底饰和血槽。键光和键帽响应资源绑定的按下、按住、松开阶段。8B 的 L/R 依照 DJMAX 的半场按键布局显示。

原版动画使用资源中的时间轴和播放方式。拍驱动片段可使用谱面小节位置，待机时取素材自身的自动播放配置。速度仪表从原版图集中选择数字，Linux 工作台实测从 6.0 调到 8.3 时两位数字一起更新。该预览模式显示的是 Gear，本机落键、完整原版 HUD 动态、Fever、人物与歌曲变体、饰件混搭和整段打歌演出仍在迁移。

本机安装中的 92 套 Gear 在四种键制下均完成渲染，共 368 个组合。Bus、Alice、Arcaea、EXTENSION 2 的 4B 和 8B 与 Python 基准进行了 40 张 960×540 画面对照，覆盖待机、按下、按住、松开、恢复及速度切换。可见区域吻合度超过 99.9%，Arcaea 等仍有局部着色差异。共用遮罩代码调整后，Bus／Summer 4K 的 1019 个 OSK 条目均与原基准的名称、字节长度及 CRC 相同。Linux 的 GUI smoke 与 55 项核心测试通过。图像和可复查日志保存于本机 `test-results/rust-original-gear/`。

### DJMAX 原版音符和示范谱

工作台的 `DJMAX preview` 已叠加本地原版音符，使用游戏中的短键、长键头身和边框素材及源坐标。原版音符尚未选定时显示 Tradition。示范谱来自 Python 基准，采用 192 tick 小节、120／180 BPM 变速和游戏的每 tick 滚动距离。测试覆盖贴住判定区的长键、漏键和提前松开的下落截断、小节线、侧轨，以及 8B 的 L/R 素材和颜色。原版预览的颜色控制和速度独立于 OSK 设置。

Linux 验证了 85 套原版音符的 4B、5B、6B 和 8B 待机及演示帧，共 340 个组合。Summer、Tradition、S16 的 84 张 960×540 画面与 Python 基准完成像素对照，按 alpha 总量归一化的最大差异为 0.109%，所有样本的可见颜色通道平均绝对误差低于 0.7／255。GUI 实测了 Bus 的长键、8B 半场键、侧轨、停止演示和返回静态预览。56 项核心测试及原版素材 GUI smoke 通过。Bus／Summer 4K 的导出条目名称、长度和 CRC 共 1019 项保持一致。

本机画面和日志位于 `test-results/rust-original-notes/`。

### DJMAX 击中爆光和动态判定

原版预览和示范谱读取各轨道的 Coolbomb 帧及判定 Prefab，保留源资源中的帧速、混合方式、位移、淡入淡出和遮罩。可以独立关闭击中爆光，调整判定的前置、后置、隐藏和高度。修复了长键跨入更快的 BPM 段时，重新计算的判定次数少于已触发次数导致预览崩溃的问题。

- 本机验证了 85 套 Coolbomb 在 4B、5B、6B、8B 下的渲染，以及全部 26 套判定的帧与导出规则。原版特效的 180 张抽样帧和 Python 基准进行了像素对照。可见颜色通道的平均绝对误差不超过 2.79／255，Default 的 BREAK 在透明度上仍有局部差异。Bus 的工作台实测覆盖了手动击键、关闭爆光和示范谱漏键。
- `.osk` 保留静态判定图。含有效原版动画时，每种对应判定额外写入五张连续帧，采用 osu!lazer 遗留皮肤的 50 毫秒帧间隔。PixelArt 的 30 张序列帧尺寸都与 Python 版一致。Summer／PixelArt／RESPECT 样包覆盖 1K–10K，1399 个归档条目全部通过 CRC 检查，已在隔离的 osu!lazer 2026.804.2.0 中导入。
- 本机截图、样包和验证日志保存在 `test-results/rust-original-effects/`。实际打歌中的动画验收、osu!stable 与 Windows 回归仍需完成。

### DJMAX 原版 Gear 的血量动画

Rust 示范谱用漏键和击中判定推动实际所选 Gear 的血量。读取 Prefab 的填充范围、补间曲线、血槽游标、掉血、回血和满血动画。血槽填充从素材的原始起点缩短，游标跟随填充。合成回归验证了血量归零、恢复满血，以及掉血动画播放途中再次掉血的触发规则。

本机 92 套 Gear 在 4B、5B、6B 和 8B 下的待机和掉血帧均通过渲染。Bus、Alice、Arcaea 和 EXTENSION 2 的 128 张采样画面与 Python 基准逐帧对照，血槽区域按 alpha 总量归一化的最大差异为 0.065%，可见颜色通道的平均绝对误差均低于 2.02／255。Linux GUI 实测记录了 Bus 的满血、漏键和恢复三个画面。Bus／Summer 4K 样包的 1019 个归档条目的名称、长度和 CRC 全部与对照一致。截图和验证日志位于 `test-results/rust-original-health/`。

### DJMAX 的 Fever 充能与演出

示范谱按短键、长键头尾和持续判定的权重累计 Fever。在同一时刻的判定全部处理后再升档，漏键退出 Fever 时保留充能。四种键制的升档时间与 Python 基准一致，第一次 ×2 发生在谱面 8.95 秒处。停止演示后可手动切换倍率。原版预览沿用各套 Gear 的进入、退出、分档动画及原版通用光带、烟雾、火焰和闪电。Fever HUD 支持前置、后置、隐藏和原来的高度范围。有已选音效时，手动进入与自动升档均会播放本地 `fever_start`。

- 本机 92 套 Gear 的四种键制均通过事件帧测试。六套代表 Gear 共 192 张采样帧，按 alpha 总量归一化的最大差异约 0.181%。Arcaea 的人物图在待机和动画中仍可能与 Python 基准不同，人物选取规则继续迁移。共用 Fever 素材另对照了 126 帧，可见颜色通道平均绝对误差低于 1.30／255。
- Linux 工作台用 Bus 验证了手动切换和自动充能升档。隔离 PipeWire 输出录到两次音效，与同一个原版 Ogg 解码后的波形相关系数均超过 0.996。57 项核心测试、GUI smoke 和无音频功能的构建检查通过。1K–10K Summer／PixelArt／RESPECT 样包的 1399 个条目的名称、长度和 CRC 全部与对照一致。
- 原画面对照、录音、样包和验证日志位于本机 `test-results/rust-original-fever/`。

### DJMAX 原版分数和 RATE

原版预览读取 Gear 自带的数字图集、RATE 标签、文字描点与透明度曲线。示范谱按短键及长键首尾事件更新分数和 RATE，长键中段的持续判定仍驱动连击和 Fever。示范谱只纳入所选原版音符可显示的侧轨。工作台可切换常规、全连、全准和失败四种演示，播放中切换会重开示范谱。失败演示在血量归零时结束当前时间轴。

- 四种演示在 4B、5B、6B 和 8B 的 320 个采样点与 Python 基准一致，覆盖分数、RATE 和各类判定的次数。92 套 Gear 在四种键制下均通过计分画面渲染。六套代表 Gear 的 168 张采样图逐帧对照，原版文字区域可见颜色的平均绝对误差低于 1.89／255。Linux 窗口实测覆盖了 Bus 的常规计分、漏键、切换全准和失败时血槽清空。
- 58 项核心测试、GUI smoke 和原版音符、判定及 Fever 的抽样回归通过。1K–10K Summer／PixelArt／RESPECT 样包的 1399 个条目的名称、长度和 CRC 全部与对照一致。
- 画面对照、样包和验证日志位于 `test-results/rust-original-score/`。


### DJMAX 示范谱的背景、暂停和失败演出

示范谱从第 96 tick（第 1 秒）起使用实际 BGA。工作台可选关闭或四档亮度，并单独调整 Gear 透过度。暂停固定谱面位置、计分和 BGA 帧，退出当前 Fever 档位并保留累计充能。恢复时读取原版 `PausePopupCountdown` 和 NGUI 图集，数字及圆环沿原版曲线播放约 3.667 秒。切换 Gear 时复用同一安装目录的倒计时资源。失败示范在血量归零时切去原视频，播放一次原版失败音效，配乐接着循环。失败三秒后可重播示范谱，切换预览或停止演示会关闭音视频。

Linux 工作台用 Bus 截取了 BGA 开始前后、两张相隔约 0.7 秒的暂停帧及 3、2、1 倒计时帧。暂停画面逐像素一致，恢复后 BGA 和音符一起推进。隔离的 PipeWire 输出在失败视频循环后仍有同一条播放流，切回 OSK 预览后音频流关闭。58 项核心测试、原版倒计时读取、时钟单测以及无媒体和仅视频构建检查均通过。Summer／PixelArt 1K–10K 样包的 1399 个条目的名称、长度和 CRC 与之前的样包一致。证据保存在本机 `test-results/rust-original-playback/`。

本机 `data.unity3d` 的 `resources.assets` 移除了 TypeTree。Rust 为 Unity `6000.3.28f1` 内置了恢复倒计时和结算演出所需的格式描述，优先使用用户提供的兼容 TPK。格式描述及 UnityPy 的 MIT 许可位于 `experiments/unity-probe/schemas/`。发行包需附该许可。原版开场、键位指引、通关演出与结算继续迁移。

### DJMAX 示范谱的通关转场与结果

示范谱完成后保留结果画面，可从该画面再播。Rust 使用原版 `StageClearAnim` 的标题、斜向遮盖和反向退场曲线，转场约 1.2 秒。结算使用原版圆环贴图，显示得分、RATE、最高连击和断连次数。计算连击时包含长键持续判定与 Fever 倍率，暂停后继续会按基准扣除 10,000 分。已选 Clear 音效时，零断连和全准分别触发相应本地音效。

4B、5B、6B、8B 的常规、全连和全准共 24 项结算对照与 Python 基准一致，覆盖暂停前后。原版素材测试检查了转场的覆盖、展开和退场时间，以及三张圆环贴图的尺寸。Linux 工作台用 Bus 和打开的 BGA 完整播放了一次全准演示，验证了转场、得分 1,000,000、RATE 100.00%、最高连击 2025、重播入口及重播首段。截图位于 `test-results/rust-original-playback/gui-clear/`。

全连／全准的舞台内奖励动画继续迁移。

### DJMAX 原版评级与全准结算特效

Rust 从本机 `MaingameResultScene` 读取三条原版结算环填充曲线、评级组件的 30 FPS 帧率和位置。S、A、B、C 各有 56 帧。滚分完成后播放对应评级，在切换评级时替换图集。图集按需在后台读取，只保留当前评级的一张合并纹理。等级闪光、S 级星光、PERFECT PLAY 徽记及两组粒子来自本机游戏。结算固定使用示范谱结束时的 BGA 帧，并在视频后台线程模糊一次。

本机素材测试对照了结算环填充和滚分时点、评级尺寸、闪光与星光曲线，以及两组共 180 个全准粒子在评级出现后 0.25 秒的触发时间。四档评级的 224 帧均检查了可见像素。59 项核心测试及无媒体、仅视频构建检查通过。Summer／PixelArt 1K–10K 样包的 1399 个条目名称、长度和 CRC 与基准一致。证据保存在本机 `test-results/rust-result-animation/`。 Linux 工作台用 Bus 跑完全准演示，实测滚分、旋转评级、闪光和粒子。评级出现前后的结算背景像素一致，同一区域模糊后相邻像素平均差值下降约 34%。另验证了暂停画面仍逐像素一致，恢复后正常推进。

本轮新增的 TypeTree 数据来自同一份 UnityPy 1.25.4 类型库，覆盖结算场景、渲染器及粒子组件。BGA 的背景模糊复用已有的 `image` 0.25.6，启用视频时才直接引用。粒子使用固定预览种子，每次重播的轨迹可复查。

本轮一次 Linux 开发构建的二进制约为 10.07 MB。该二进制与四个裁剪后的 FFmpeg 库压入 Zstandard SquashFS 后约为 4.90 MB。这个压缩样本只用于评估体积，发行 AppImage 的启动器、许可材料和干净系统离线运行仍需一起验收。

### DJMAX 开场和按键指引

Rust 从本机读取 `eyecatch_in` 的显现曲线、`Outgame_1` 的开场素材和 `bga_off_bg`。开启 BGA 时，开场取本机 glory day 片段的 3.4 秒处作为静帧。开场显现 1 秒，淡出 0.65 秒。打开按键指引时，两段演出重叠 0.30 秒。4B、5B、6B、8B 的指引均播放 2 秒，使用 `SteamIngameKeyGuide` 对应键制的动画和 KeyGuide 图集。按键提示与 Gear 使用相同的世界坐标、排序和合成。开场结束时谱面从零开始，演示的 BGA 在谱面第 1 秒进入。工作台的 Key guide 开关默认开启，可在开始演示前关闭。

Linux 用 Bus 实测了四种指引、关闭指引后直接进入谱面、开场卡片和 BGA 开始前后的画面。资源测试核对了四种指引的可见图层数与淡出曲线，验证 5B 的两个中间键和 8B 的 L/R 提示。59 项核心测试、七项 GUI 时钟和本机素材测试、无媒体和仅视频的构建检查通过。Summer／PixelArt 1K–10K 样包的 1399 个条目名称、长度和 CRC 与基准一致。截图和验证日志保存在 `test-results/rust-opening/`。

### DJMAX 舞台内的 MAX COMBO 与 PERFECT PLAY

Rust 从本机的两套 Gear 奖励 Prefab 读取标题、图标、亮片及对应的遮罩。每个遮罩按资源绑定的渲染器使用。全连或全准演示结束后先在 Gear 上播放 3.5 秒，随后进入 STAGE CLEAR 和结算。普通通关沿用较短的退场时序。初始高度为零的全连图标会沿源曲线展开。

两套演出在五个采样时点共 10 张 960×540 画面与 Python 基准进行了对照。按可见区域归一化的最大 alpha 差异约 0.064%，可见颜色通道的最大平均绝对误差约为 0.183／255。Linux 窗口分别跑完了全连和全准演示，验证标题、图标、STAGE CLEAR 和最终分数。八项 GUI 与真实素材测试、无媒体和仅视频的构建检查均通过。同一份 Summer／PixelArt 1K–10K 样包的 1399 个文件条目与基准一致。截图、像素对照和验证日志保存在 `test-results/rust-stage-awards/`。

### DJMAX 时机提示与侧轨警示

工作台从本机 `RateMeter/RateIndicator` 读取 FAST／SLOW 图、时机标记、刻度字形和补间。NORMAL、HARD、MAX 使用各自的三档刻度，缩放过渡为 0.25 秒，最多同时保留五个命中标记。时机提示可选择前置、后置、只显示刻度或文字、隐藏及高度。示范谱的长键首尾触发时机提示，长键中段仍按持续判定更新连击。静态预览中按住 Shift 点击舞台左右两侧可分别试看 FAST 和 SLOW。

侧轨面板与渐变光效读取 Gear 的 `AnalogGuideL/R` 动画。警示由各侧下一颗音符的起始 tick 提前触发，经谱面的变速映射换算时间。可选择全部、面板、光效或关闭，移动面板时光效保持原位。Linux 工作台实测了手动 FAST／SLOW，以及 Bus 演示中从左侧警示进入双侧警示的过程。

五张时机提示采样和 Python 基准的可见图像边界相同。按 alpha 总量归一化的最大差异约 2.19%，主要集中在刻度和字形的采样边沿。Bus 左右侧警示的八张采样中，可见变化区域的平均颜色误差最高为 0.42／255。60 项核心测试、十项 GUI 与真实素材测试、无媒体和仅视频的构建检查通过。Summer／PixelArt 1K–10K 的 1399 项与 Bus／Summer 4K 的 1019 项归档文件均通过名称、长度和 CRC 对照。证据位于 `test-results/rust-timing-hud/` 和 `test-results/rust-side-warnings/`。

侧轨改动后再次跑完本机全库回归。92 套 Gear 的 368 个键制组合及 85 套音符的 340 个键制组合均通过原版预览渲染。

### DJMAX 轨道键光高度

原版预览的 `Key light` 提供全高、半高、四分之一和关闭，默认全高。沿 Gear 的 `m_keyPressBarAnim` 缩放光效素材，保留原点、宽度、键帽和击中爆光。Bus 与 Arcaea 的 4B 和 8B 对照共覆盖 16 张图，另验证 8B 两个 L/R 键的键光。相较 Python 基准，键光边界最多差 1 像素，可见变化区的平均颜色误差最高为 0.81／255。Linux 工作台实测四个档位，证据保存在 `test-results/rust-key-light/`。

### DJMAX FADER FOG

原版预览的 `FOG` 默认关闭。所选 Gear 提供发射器时，可开启原版图标和粒子。工作台使用原纹理、发射率、速度和旋转曲线、颜色渐变及粒子上限。Bus 的资源规定每秒发射 50 次，最多同时保留 60 个粒子。重播会重启粒子时间轴，暂停和恢复倒计时期间随谱面冻结。

Bus 4B 的五张 960×540 采样覆盖关闭、图标初始帧和三个粒子时点。对照 Python 基准，效果边界最多差 1 像素，可见变化区域的平均颜色误差最高约 0.86／255。Linux 窗口开启 FOG 后，暂停时相隔约 0.7 秒的两张舞台截图逐像素一致，恢复后雾效继续推进。无媒体和仅视频构建检查通过。Summer／PixelArt 1K–10K 和带 Bus 饰件的 4K 输出分别有 1399 和 1019 项文件通过名称、长度和 CRC 对照。本机证据位于 `test-results/rust-fog/`。

### 皮肤库缩略图和音符分类

音符、Gear、判定和连击列表按可见行在后台读取原版缩略图。Gear 优先使用安装中的 MiniGear 图，判定取 MAX，连击拼出原字形的 123。音符对 4B 普通轨的短键裁掉透明边缘，再按轮廓比例标记「球」「砖」或「球／砖」。搜索支持组件名称以及「球」「砖」、Ball、Brick。

本机成功生成全部 232 张图，涵盖 85 套音符、92 套 Gear、26 套判定和 29 套连击。Summer 识别为球，Tradition 识别为砖。Linux 窗口验证了四类列表、名称过滤和音符形状过滤。无媒体构建、仅视频构建及 GUI smoke 通过。原素材缩略图与窗口截图位于 `test-results/rust-thumbnails/`。

### 首次使用引导和工作台主题

Rust 工作台使用 Material 3 的表面与主色角色，沿用项目的紫色系。五步引导直接使用当帧的控件位置，包含定位 DJMAX、选择组件、切换预览、勾选键数和保存 OSK。导出区域固定在右侧底部。引导可用鼠标操作，也支持 Tab、Shift+Tab、回车和 Esc。完成或跳过后在当前用户配置目录记录状态。Linux 使用 XDG 配置目录，Windows 使用用户的 AppData。顶部 `Getting started` 可以重开，`Manual` 打开带配图的 Rust 手册。 [Material 3 颜色角色](https://developer.android.com/develop/ui/compose/designsystems/material3#color-usage)

Linux 以新配置实测首次出现、键盘上一步、跳过、重启后保持关闭、手动重开，并核对 900×540 窗口下的五处高亮。另从引导中操作 Steam 自动定位、选择本机 Summer、切换两个预览、勾选 2K 并写出 OSK。样包含 1285 个条目，CRC 检查通过，`skin.ini` 含 2K、4K、5K、6K 和 8K。60 项核心测试、GUI smoke、无媒体及仅视频构建均通过。截图、样包和日志位于 `test-results/rust-onboarding/`。

### DJMAX Gear 角色变体和 Fermion 粒子

Rust 读取 13 套 Gear 的角色与歌曲换图控制器。普通角色组按源对象表选取。First Kiss 的左右头像各自使用原版的四档概率，少女前线按原分组选择正常或受损立绘及徽标，Blue Archive 使用与歌曲匹配的贴图，缺少匹配时从 15 组资源中抽取一组。工作台在同一次运行中为原版预览、OSK 预览和导出共用同一选择，命令行采用可复现的默认选择。

本机将两组选择分别在待机和 Fever 下采样，共 52 张图。12 套 Gear 的变体对照中，可见变化区的平均颜色误差最高约 2.41／255。本轮各键制的全库 Gear 回归通过。Blue Archive 生成了两首歌对应的 4K 样包，每份的 3973 个文件通过 CRC 校验，OSK 预览和包内首帧底饰逐像素相同。Bus／Summer 4K 样包的 1019 个条目与基准一致。验证输出位于 `test-results/rust-gear-variants/`。

Fermion 使用原版 10 槽粒子池。每次按键轮换粒子槽，每段使用原图的 15 帧及 30 FPS，按原范围在底部产生粒子。试玩与示范谱均使用实际按下时点。Linux 用 4B、8B 验证按键与演示，在原版预览里实测了连续两次击键。和 Python 基准对照，两个粒子采样的可见变化区平均颜色误差均低于 0.41／255。截图和日志位于 `test-results/rust-fermion/`。

### DJMAX Muse Dash Gear 的跑步与攻击

Rust 从预制体读取各键制共用的 60 FPS 按键动画。长按循环会按曲线短暂切回跑步，松手后衔接最后一次攻击。8B 的 L/R 大键也使用这组动画，SIDE 侧轨独立处理。工作台的手动输入和示范谱沿用各自的按键时点。

用 4B、5B、6B、8B 的 56 张画面对照 Python 基准，角色区域的平均透明度误差最高约 0.001%。Linux 工作台实测了按下、长按、松手及示范谱。本机证据位于 `test-results/rust-muse-dash/`。

隔离的 Linux osu!lazer 2026.804.2.0 实际载入 Muse Dash／Summer 4K 和对照谱。旧 Rust 和 Python 样包都能复现底饰透明缺口。原版预制体中三排滚动背景共用底饰遮罩，旧分组却按初始坐标将它们归到右侧，部分背景随右饰裁切丢失。Rust 将这些背景归回底饰，侧饰动画关闭时也保留底部滚动。

修复后的 `.osk` 有 1187 个归档条目通过 CRC 校验，240 帧高清底饰中包含 80 张不同画面。每帧的底饰内部抽查 25 个像素，最低 alpha 为 254／255。重新导入隔离客户端后跑完了对照谱，确认底饰完整、圆形长键能显示、血条随漏键缩短。该轮客户端实测覆盖 4K 下落与漏键流程。Windows、stable、其他键数和上滚仍在验收。Bus／Summer 4K 的 1019 个归档条目与基准一致。

### 原版预览中的饰件混搭

左、右和底部饰件默认跟随 Gear。解开绑定后，三处的选择同步用于 DJMAX 预览、OSK 预览和导出。原版预览按原位置和渲染顺序叠合各来源，并使用原版遮罩、节拍和按键时点。轨道、判定线、键光和分数仍取自基础 Gear。恢复绑定时保留上次独立选择，下次解开可以接着调整。

Linux 工作台验证了 Bus 基础 Gear、Alice 左饰、关闭右饰和 Arcaea 底饰，也复测了恢复绑定。工作台生成的 4K 样包共 448 个文件，全部通过 CRC 校验。回归测试另验证了 Muse Dash 作为底饰时可响应 Bus 的按键，基础轨道和键光在选定区域逐像素一致。本机全库 Gear 回归及无媒体、仅视频和完整媒体构建通过。截图和样包位于 `test-results/rust-decoration-mix/`。

混搭样包导入隔离的 osu!stable b20261118.1，通过 Auto 完成 4K 下落对照谱并取得 100% 准确率，实机显示圆形长键、判定、击键光效和对应饰件。关闭 Auto 后，连续漏键使右侧的传统血条缩短。客户端运行于 Linux 的独立 Wine 前缀。验证输出位于 `test-results/rust-client-compat/stable/`。

### Linux 客户端与 AppImage 候选

用 Arcaea／Tradition／PixelArt 的上滚样包实测了八条普通轨道和十条普通轨道。osu!stable b20261118.1 使用传统血条样包，Auto 完成 8K 上滚。osu!lazer 2026.804.2.0 使用原位血条样包，Auto 完成 10K 上滚并得到 1,000,000 分。实机画面显示了顶部饰件、长键、轨道光效和判定。样包及客户端证据位于 `test-results/rust-client-compat/`。

Ubuntu 24.04 环境生成的 AppImage 实测为 6,056,440 字节。最初在本机编译的候选需要 glibc 2.43，换成 Ubuntu 24.04 编译后使用 glibc 2.39。断网容器通过了命令行启动、原生窗口、自定义皮肤、对照谱和真实 Bus／Summer 4K 导出。后者的 1019 项文件名、字节长度和 CRC 与本机开发版一致。相同的四个共享库也通过了本机原版 BGA 和失败视频的解码与前后跳转测试。包体清单、实际运行日志和候选包位于 `test-results/rust-distribution/`。

## Windows 10 普通账号离线复测

测试系统为 Windows 10 22H2 x64。使用独立标准账号，通过该账号的 Steam 注册表和 `libraryfolders.vdf` 定位到只读测试盘中的 DJMAX 安装。盘中使用本机安装的原版素材。工作台、两套 osu! 测试配置和产物都保存在测试账号中。

- 完整 EXE 为 5,352,960 字节，清单为 `asInvoker`。离线通过版本查询、组件解包和 GUI 自检。工作台能识别库、显示音符缩略图、扫描 Fever/Clear 音效并播放原版 BGA 和失败视频。
- 用单文件 EXE 和 Ubuntu 24.04 AppImage 分别离线生成 Bus／Summer 4K。两包各有 1022 项，包含 Gear 原位血条布局和三段原版 Ogg。逐个文件对比 SHA-256，有 1016 项一致。其余六张底饰帧各有一个像素的通道值相差 1。检查运行时或样包时分别使用 `test-results/rust-client-compat/windows/` 和 `test-results/rust-distribution/ubuntu24/current-offline/` 中的记录。
- osu!lazer 2026.1117.0 在 Windows 测试账号下导入此包及 4K 对照谱。实机截图显示了 Bus 饰件、原位血条和 Summer 球形音符，Autoplay 取得 1,000,000 分和 100.00% 准确率。
- 同一 EXE 用 `--legacy-health` 导出的 4K 包通过全部 1018 项 CRC 检查。该包导入 Linux 的隔离 osu!stable b20261118.1 后实际显示了球形长键、键光、Bus 底饰和右侧传统血条，Autoplay 取得 1,000,000 分和 100.00% 准确率。Windows 虚拟机上的官方 stable 客户端停在创建图形上下文，尚未执行原生 Windows stable 的导入和打歌验收。对应证据在 `test-results/rust-client-compat/stable/` 与 `test-results/rust-client-compat/windows/`。

## 目录和保存窗口

- Linux 从首次引导打开目录选择器，取消后返回同一步。再次打开并选择真实 DJMAX 安装后，读取了原版皮肤目录。在工作台组合 Bus、Tradition、PixelArt 和 RESPECT，保存窗口填入四个组件的名称。4K 皮肤的 1063 个归档条目通过 CRC 校验。重名文件的 SHA-256 在第二次保存尝试后保持一致。
- Linux 把 4K 对照谱保存到中文目录，文件名使用自定义中文，三个归档条目全部通过 CRC 校验。Windows 10 标准账号在离线环境中从目录选择器浏览 D: 并加载 DJMAX，另用 Steam 自动定位复验。Alice 的 4K 皮肤和对照谱通过各自的保存窗口写入下载目录，共 429 项皮肤内容与三项对照谱内容通过 CRC 校验。
- Windows osu!lazer 2026.1117.0 导入从保存窗口生成的 Alice 皮肤与对照谱，实际显示了砖形短键和长键。Autoplay 完成 4K 谱并取得 1,000,000 分和 100.00% 准确率。
- Windows 恢复了 Python 版在同一目录内发布新文件的行为。离线标准账号实测旧 Rust EXE 在 exFAT 测试盘上因硬链接失败，新 EXE 成功写入 Alice 4K 和对照谱，皮肤文件名包含中文。两个归档分别有 429 和 3 项，均通过 CRC。重复导出返回错误，现有文件的 SHA-256 保持一致，测试目录中无残留的部分文件。通过同一 EXE 的保存窗口选择 exFAT 盘，另生成了含 4K、5K、6K、8K 的自定义皮肤，CRC 全部通过。 [Windows 文件系统功能对照](https://learn.microsoft.com/en-us/windows/win32/fileio/filesystem-functionality-comparison)
- 最新 Ubuntu 24.04 AppImage 为 6,187,512 字节，Windows EXE 为 5,436,928 字节。前者在断网容器实测窗口及原版 Bus／Summer 4K 导出，后者在 Windows 普通账号实测窗口、原版导出和 exFAT 保存。60 项核心测试与 2 项 Unity 适配器测试通过。候选包、截图、日志和样包位于 `test-results/rust-dialogs/`。

## Coolbomb 绑定和 8K L／R 切换

- Linux 读取本机 85 套音符与同名 Coolbomb，逐套导出 4K 和启用 L／R 的 8K。85 个归档都通过 CRC，包含可见的爆光帧，8K 固定八条等宽轨道。Summer 的默认爆光与显式指定 CoolbombSummer 的 PNG 逐字节一致，另验证了独立选用 Tradition、由 osu! 使用自己的默认爆光，以及关闭爆光时写入透明图。
- Linux 桌面工作台中，在 Summer 已加载时切换 L／R，预览只更换 8K 最外侧两列的贴图。通过两个保存窗口分别导出手选 Tradition 和恢复跟随 Summer 的皮肤。两包的爆光 PNG 与各自命令行导出逐字节一致，均保留 8K L／R。60 项核心测试和原版音符 GUI smoke 通过。样包、画面对照和验证记录位于 `test-results/rust-effect-binding/`。
- 原版音符命令行导出默认使用同名 Coolbomb。`--coolbomb <name>` 可指定组件，`--coolbomb none` 交给 osu! 自选爆光，`--no-hit-explosions` 则隐藏爆光。

## 命令行迁移验收

- Linux 已验证 `--list`、`--game` 和 `--output`。目录列表与 Python 基准逐字节一致，包含 85 套音符、92 套 Gear 和两类音效列表。默认导出、中文目录和自定义标题、1K／3K／10K 上滚、自定义和客户端默认音符均通过归档检查。Fever 和 Clear 的三个默认 Ogg 随包导出。
- Ubuntu 24.04 断网容器运行 AppImage，完成 DJMAX 目录枚举、Summer 4K／8K 导出及原生窗口自检。Windows 10 离线普通账号通过单文件 EXE 的帮助、Steam 自动定位、手动定位、中文文件名导出和窗口自检。Windows 直接从虚拟光驱读取素材曾出现中断，导出验证使用同一套只读测试素材的本地副本。Windows 和 Linux 的 Summer 样包均有 929 项，928 个素材文件逐字节一致，`skin.ini` 仅有指定标题差异。
- Ubuntu 24.04 AppImage 实际为 6,195,704 字节，Windows x86_64 EXE 为 5,434,880 字节，Windows 清单继续使用 `asInvoker`。60 项核心测试与 4 项 Unity 适配器测试通过。候选包、归档和日志位于 `test-results/rust-cli/`。

## OSK 预览的判定线、长键和键光

- 舞台使用固定的 16∶9 参考画面，缩放窗口时轨道、左右饰件和 HUD 共用同一比例。预览直接采用导出配置里的 `HitPosition`、`JudgementLine` 和轨道边线颜色。根据 osu!lazer 的长键位置逻辑，提前按下时音符仍向判定线移动，过线后首部才贴住判定线，中段按剩余范围裁切。漏接或提前松手后，长键在 60 毫秒内变暗。 [长键位置](https://github.com/ppy/osu/blob/3c1c96f742e7aae2ff67a7361e058fe91ca3b955/osu.Game.Rulesets.Mania/Objects/Drawables/DrawableHoldNote.cs) · [长键颜色](https://github.com/ppy/osu/blob/3c1c96f742e7aae2ff67a7361e058fe91ca3b955/osu.Game.Rulesets.Mania/Skinning/Legacy/LegacyBodyPiece.cs)
- 用 Linux 桌面实测 Arcaea／Summer／PixelArt 的上下滚和 Bus／Tradition／PixelArt 的下落，覆盖球形和砖形长键的提前按下、接住、提前松手和重新按住。用 `Test hit` 和点击外侧轨道验证试击。逐帧检查确认光柱松手后随时间收缩淡出，两类特效开关分别生效。 [键光的松手时间](https://github.com/ppy/osu/blob/3c1c96f742e7aae2ff67a7361e058fe91ca3b955/osu.Game.Rulesets.Mania/Skinning/Legacy/LegacyColumnBackground.cs)
- 60 项核心测试和 7 项 GUI 测试通过。Ubuntu 24.04 断网 AppImage 实测窗口及真实 Summer 4K／8K 导出，Windows 10 普通测试账号离线通过原版音符窗口自检及同一皮肤导出。两平台的归档逐字节一致，也与修改前的 Linux 归档一致。AppImage 为 6,195,704 字节，EXE 为 5,442,560 字节，Windows 清单为 `asInvoker`。候选包、截图、归档和日志位于 `test-results/rust-osk-feedback/`。

## 工作台自动连接与皮肤选择

- Linux 首次启动自动找到 Steam 安装并选中 Tradition、Bus、PixelArt、RESPECT 及默认 Fever、Clear 音效。连续单击 Alice、Arcaea、BlueArchive 后，工作台采用 BlueArchive。再次切换音符并选 `Custom notes` 后，预览保持自定义音符。Gear 的前后切换在 Bus 和 Cat 之间生效。`osu! default` 也已验证可省略该组件，Gear-only 导出包含键帽素材和三段默认原版 Ogg，由客户端提供音符图。
- Linux 桌面默认组合生成的 4K 包有 1134 个条目。和显式启用默认音效的同配置 CLI 样包相比，所有素材逐字节一致，`skin.ini` 的作者字段使用各入口已有的署名。更换游戏路径、引导的上一步和跳过、在无 Steam 的断网环境导出内置音符均已验证，使用手册的两张截图已更新。
- Windows 10 普通测试账号在断网环境使用模拟 Steam 清单自动定位真实素材副本，工作台启动后显示默认组合，并成功导出 4K。Windows 和 Linux 的无额外音效默认样包均有 1131 个条目，1117 个逐字节一致。其余 14 张光效和底饰 PNG 的最大通道差值为 1。Ubuntu 24.04 AppImage 为 6,199,800 字节，Windows EXE 为 5,440,512 字节，Windows 清单为 `asInvoker`。60 项核心、7 项 GUI 与 4 项 Unity 适配器测试通过。候选包、截图、样包和测试记录位于 `test-results/rust-library-flow/`。

## Rust 发行流程与原生 Windows 验收复查

- 用成品 AppImage 和 EXE 复现了新增的跨平台命令行验收。两种候选均在断网环境读取合成 Addressables 目录并导出 1K、4K、8K 和 10K。Windows 使用独立普通账号。两份 `.osk` 的五个归档条目与 SHA-256 一致，全部 PNG 引用和 ZIP CRC 已检查。命令行报告见 `test-results/rust-distribution-ci/`。
- Rust 发行工作流复用候选包构建，等待原生 Windows 命令行验收和 Linux 成品测试。用 `actionlint` 检查了两个工作流，并在本机演练了标签校验与 FFmpeg 对应源码的收集。GitHub runner 的完整工作流仍待执行。
- 原生 Windows 10 的 osu!stable 在已完成安装的测试目录启动后显示 `osu! was unable to obtain a graphics context`，错误发生在导入皮肤和开始打歌之前。复制到新测试目录的客户端停在更新器。日志和截图位于 `test-results/rust-native-stable/`。原生 Windows osu!stable 打歌仍待验收。

## 皮肤库组合搜索与 OSK 试击

- Linux 工作台加载本机 DJMAX 素材后，`TAPSONIC 球` 和 `ball TAPSONIC TOP` 各自只显示 TAPSONIC TOP，`砖 tapSONIC` 只显示 TAPSONIC。选中 TAPSONIC TOP 后，原版缩略图和 OSK 预览使用了同一套素材。全库测试重新读取了 85 套音符、92 套 Gear、26 套判定及 29 套连击。
- Bus／TAPSONIC TOP／PixelArt／RESPECT 的 4K 预览在分别通过按钮和轨道试击后显示连击 1 和 2。右键试断连显示 BREAK，清除旧连击，随后试击从 1 重新计数。关闭试玩音频后在窗口通过 Esc 退出试玩。
- 60 项核心测试和 9 项 GUI 测试通过。Ubuntu 24.04 断网环境使用成品 AppImage 启动原生窗口，导出合成 1K／4K／8K／10K 和原版 Summer 4K／8K。两个样包分别有 5 和 929 项记录，均通过 ZIP CRC 检查。候选包、样包、日志和截图位于 `test-results/rust-trial-search/`。
- Windows 10 普通测试账号断网运行单文件 EXE，通过原生窗口、原版音符预览及导出自检。导出的 Summer 4K／8K 与 Linux 样包 SHA-256 一致。AppImage 为 6,199,800 字节，EXE 为 5,444,096 字节，Windows 清单使用 `asInvoker`。

## OSK 预览切换

- Linux 工作台从 Bus 切换到 Arcaea，以及从 4K 下落连续切换到 10K 上滚。等待时，旧轨道、音符、判定线和饰件一起保留，首张新舞台图就绪后一起换入。快速调节时用 90 ms 的间隔合并请求，已取消的加载结果不会覆盖当前选择。
- 输入不存在的本地 TPK 路径，窗口保留上一套预览并提供重试。清空路径后，舞台重新加载并恢复就绪提示。验证截图和计时记录位于 `test-results/rust-preview-swap/final-gui/`。
- 60 项核心和 9 项 GUI 测试通过。Ubuntu 24.04 断网使用成品 AppImage 启动窗口并导出合成 1K／4K／8K／10K 和真实 Summer 4K／8K 样包。全部归档 CRC 通过，Summer 样包与本次修改前逐字节一致。
- Windows 10 断网普通账号通过窗口和原版音符自检，导出的 Summer 4K／8K 与 Linux 样包 SHA-256 一致。AppImage 为 6,199,800 字节，Windows EXE 为 5,447,168 字节。候选包和完整日志位于 `test-results/rust-preview-swap/final/`。

## OSK 血条试击与 Windows 客户端复核

- Linux 工作台加载 Bus／Tradition／PixelArt 的原版素材。模拟十次漏键后，左侧原位血条和切换到传统布局后的独立血条都缩短。Shift 点击使用导出的 200 判定贴图。模拟无法启动音频设备时，预览进入静音试玩，Esc 可以结束。截图位于 `test-results/rust-preview-health/gui/`。
- Windows 10 普通账号用 stable 自带的 32 位 OpenTK 做图形探测。系统 OpenGL 为 GDI Generic 1.1，应用本地 Mesa 的 llvmpipe／softpipe 分别创建了 OpenGL 4.6／3.3 上下文。Direct3D 11 的默认设备和 WARP 设备也能在独立探针中创建。探针日志位于 `test-results/rust-stable-wgl/methods.log`。 [Mesa LLVMpipe 的 Windows 构建说明](https://docs.mesa3d.org/drivers/llvmpipe.html)
- 使用本地已核对哈希的原版 stable 可执行文件，在原测试目录分别试了应用本地 Mesa 和客户端兼容模式。两次均停在图形上下文错误，未触发皮肤导入。已还原测试目录的配置和虚拟机网络。客户端记录及截图位于 `test-results/rust-stable-wgl/`。
- 新候选在 Windows 10 断网普通账号下通过原生窗口和原版皮肤导出自检，并用真实 Bus Gear 验证了右键漏键时左侧血条缩短。断网 Linux 的 Bus／Summer／PixelArt／RESPECT 4K 导出生成原位血条和传统血条两个样包，共 1127 项和 1126 项内容，均通过 CRC 检查且分别与修改前的同配置样包逐字节一致。60 项核心和 9 项 GUI 测试通过。AppImage 为 6,203,896 字节，EXE 为 5,446,656 字节。候选包、截图和记录位于 `test-results/rust-preview-health/`。

## 简体中文工作台

- Linux 在中文系统语言下显示简体界面，终端可指定中文或英文。中文版覆盖皮肤库、使用引导、预览和导出，包括保存窗口的按钮和文件名。AppImage 在断网环境分别以两种语言启动，通过 1K／4K／8K／10K 样包和清单对照，导出逐字节一致。真实 Summer 4K／8K 与上一候选的同配置包也逐字节一致。
- 用本机 DJMAX 素材搜索 `TAPSONIC 球`，列表只显示 TAPSONIC TOP。Linux 通过 X11 的 Fcitx5 拼音输入皮肤名称 `皮肤`，导出的 `皮肤.osk` 有 2031 项，CRC 校验通过，`skin.ini` 记录同名。断网的中文 AppImage 也通过界面保存了内置音符样包 `我的练习皮肤.osk`，验证了逐轨配色右键复位。配图和记录见 `test-results/rust-zh-ui/`。
- Windows 10 断网普通账号读取系统界面语言 0x0804，打开中文工作台，用本机素材从中文保存窗口导出，并在文件名和 `skin.ini` 中验证了同一中文皮肤名。两平台的 Summer 样包 SHA-256 相同。10 项 GUI 测试通过。AppImage 为 6,207,992 字节，Windows EXE 为 5,454,848 字节。 [Windows 用户界面语言 API](https://learn.microsoft.com/en-us/windows/win32/api/winnls/nf-winnls-getuserdefaultuilanguage)

## 本机游戏组件逐套导出

- 旧候选只选择 Fever 或 Clear 音效时，会把包含 Ogg 的皮肤误判为空。修复后，只有所有素材均为空的导出才会被拒绝。成品 AppImage 的默认音效样包包含 `skin.ini` 和三段原版 Ogg。
- 用 Python 版独立读取的目录驱动 Rust 成品 AppImage 导出。85 套原版音符、92 套 Gear、26 套判定、85 套 Coolbomb、29 套连击、70 套 Fever 和 38 套 Clear 共 425 套组件，均通过 1K–10K 归档检查。校验覆盖 ZIP CRC、每种键数的列宽、配置引用的 PNG 和连续帧编号。音符使用 DJMAX 8B L／R 贴图验证 8K，Gear 使用传统血条配置。所有音效的 Ogg 与原素材逐字节一致。
- 早期全量导出超时的 Dreamit、Toktoktok、PixelArt 和 Clearbluesky 均通过十种键数的复查。11 套 Gear 的超长动画触发了常规分辨率回退，仍保留连续帧。最慢的是 Summer Gear，导出耗时 951 秒，50,707 个条目全部通过 CRC，共 4,993,289,254 字节。每种键数引用了 7,200 帧底饰序列。相同配置关掉底饰后耗时 16.12 秒，关闭全部饰件后耗时 0.44 秒。完整 Summer Gear 的超大 ZIP64 样包仅通过归档校验，尚未做 osu! 实机导入。
- Ubuntu 24.04 断网环境通过原生窗口自检。用同一候选导出的 Summer 音符 4K／8K 样包与修复前逐字节一致。61 项核心测试和 10 项 GUI 测试通过。
- Windows 10 断网普通账号运行单文件 EXE，从本机 DJMAX 目录和原版音效包的校验副本导出了同一份纯音效样包。Windows 样包的 ZIP CRC 通过，且与 Linux 样包逐字节一致。测试盘直读未能识别默认音效，成功结果使用虚拟机硬盘中的副本。Ubuntu 24.04 AppImage 为 6,207,992 字节，Windows EXE 为 5,454,848 字节，清单为 `asInvoker`。
- 用 Python 版的开发环境运行 `scripts/verify_rust_catalog.py` 和 `scripts/verify_rust_exports.py`。传入 `--binary`、`--game` 和 `--report` 复验。第二个脚本会为每套组件写一行 JSON，检查后清理它生成的临时样包。候选包、报告和用于复查的长动画样包位于本机 `test-results/rust-full-corpus/`。

## 长动画导出性能与客户端检查

- 发行构建提高了图像处理和舞台合成相关 crate 的优化级别。使用相同的 Summer Gear 4K 配置做本机对照，原候选约 202 秒，优化构建约 168 秒，Ubuntu 24.04 断网成品 AppImage 约 152 秒。三个归档均为 668,460,466 字节，逐字节相同。AppImage 为 6,289,912 字节，Windows EXE 为 5,549,056 字节，均低于 10 MB。
- 新 AppImage 在断网环境通过原生窗口自检，333 套音符、判定、Coolbomb、连击和音效通过 1K–10K 归档复验。10 项 GUI 测试通过。性能样包、候选包和报告保存在本机 `test-results/rust-large-import/`。
- lazer 的 mania 底饰从 `StageBottom` 读取连续编号的贴图，并按 60 FPS 播放。底饰加载使用固定帧时长，调整 `AnimationFramerate` 后也会按此读取。 [底饰加载](https://github.com/ppy/osu/blob/57991d1633e33d4e63b52eda80b7f5c448c0b58f/osu.Game.Rulesets.Mania/Skinning/Legacy/LegacyStageForeground.cs) [动画帧长](https://github.com/ppy/osu/blob/57991d1633e33d4e63b52eda80b7f5c448c0b58f/osu.Game/Skinning/LegacySkinExtensions.cs)
- 保留实测的 Summer Gear 全动画 1K–10K ZIP64 样包。Linux 独立 lazer 成功导入和选用皮肤，加载 10K 对照谱时触及测试进程的 7 GiB 内存限制。该布局的 7,200 张底饰贴图为 844×480，若逐张解码为 RGBA，单是像素数据约 11.67 GB。Linux 隔离的 stable 在导入整个样包时记录 `StackOverflowException`。全动画 4K 样包在同一套 stable 环境中可以导入并选用。
- 新增独立的「底饰动画」开关和 `--static-bottom`。92 套 Gear 均通过静帧 1K–10K 导出检查。Summer Gear 的样包有 321 项、20,445,046 字节，导出耗时 18.91 秒。十种键数的普通分辨率底饰均与全动画样包的首帧逐字节一致。Bus 4K／8K 开启侧饰动画时，默认底饰配置的导出与旧候选逐字节相同。
- 同一份 Summer 静帧样包在 Linux lazer 的 10K 和 Linux 隔离 stable 的 8K 中均实际显示舞台并用 Auto 完成对照谱，得分 1,000,000，准确率 100%。本机截图位于 `test-results/rust-large-import/lazer-static-game/` 和 `test-results/rust-large-import/stable-static-autoplay/`。
- Windows 10 断网普通账号通过单文件 EXE 的窗口自检并导出 Bus／Summer 4K 静帧上滚样包。与 Linux 样包比较，649 个条目的名称和 `skin.ini` 配置一致。8 张键帽贴图的个别像素最大通道差为 1。Windows 原生 lazer 在该测试账号下记录了样包导入成功。最终 AppImage 为 6,289,912 字节，EXE 为 5,550,080 字节，Windows 清单为 `asInvoker`。

## 真实 UnityFS 目录和随机读复核

- 在本机 DJMAX 安装中核对了 13 个 Addressables 包及 `StreamingAssets/Packs` 中的 7 个普通 UnityFS 包。1 个 v7 和 19 个 v8 的目录与 Python 读取器一致，覆盖 36 个条目、32,721 个数据块。159 个范围共 651,264 字节逐字节一致，其中 31 个范围跨越数据块边界。采样包含从条目末尾向前回读，覆盖无压缩及 LZ4HC 数据块。
- `Packs` 中 110 个曲目容器使用相同的 v6 占位包头。声明长度为 12,745,348 字节，本机这些文件的实际长度均与声明不同。读取器继续严格校验 UnityFS 包长。工作台示范使用短预览素材和内置对照谱。 [曲目包与录屏核对](谱面播放与皮肤导出.md#曲目包与录屏核对)
- 运行根项目的 `cargo +1.99.0 build --locked`，再用带有 `lz4` 的开发环境运行 `python scripts/verify_rust_bundles.py --binary target/debug/respect2mania --game "<游戏目录>" --report test-results/unityfs-reading.jsonl`。本机报告位于 `test-results/rust-real-bundles/installed-verified.jsonl`，只保存目录匹配结果、范围统计和摘要。61 项核心测试通过。

## Windows 原生 stable 图形初始化

- 使用 Windows 10 22H2 虚拟机中的独立普通账号，为官方 stable 客户端记录 .NET 异常事件。关闭该测试账号的 Optimus 兼容选项后，分别在普通和兼容渲染模式下启动。普通模式因 OpenGL 版本不足切到 ANGLE，两个模式随后都在创建 EGL 窗口表面时返回 `BAD_ALLOC`。
- 两次运行均停在开始导入皮肤之前，仍需验证原生 Windows stable 的导入与实际打歌。测试恢复了账号原配置和虚拟机网络。按客户端进程过滤的记录位于 `test-results/rust-stable-native-followup/trace-exceptions.json`。 [Microsoft .NET 异常跟踪事件](https://learn.microsoft.com/en-us/dotnet/framework/performance/exception-thrown-v1-etw-event)

## 外部 TPK v2 类型库

- 旧候选在读 UnityPy 1.25.4 自带的 `lzma.tpk` 时因包版本为 2 而退出。Rust 现可读取 v2 的版本化公共字符串表并沿用现有的类型树解析器。v2 读取支持无压缩、LZ4、LZMA 和 Brotli，复用依赖树中的解码库。外部类型库仍由用户按需选择。 [TPK 格式的参考实现](https://github.com/K0lb3/tpk_ar/blob/master/tpk_ar/string.py)
- DJMAX 的 `resources.assets` 缺少内置 TypeTree。使用 v2 类型库后，该文件中实际抽取的 3 张 BC7 和 2 张 RGBA32 纹理与 UnityPy 解码后的 RGBA 像素逐字节一致。将同一份类型库重新压缩成 LZ4、Brotli 或无压缩版本，从三种包读取的真实 RGBA32 样本与原始 LZMA 包逐字节相同。Summer 的 4K、5K、6K、8K、10K 样包和 Fever／Clear 音效列表也与使用原包自带 TypeTree 的结果一致。七项 Unity 适配器测试通过。
- Ubuntu 24.04 的 AppImage 和 Windows 10 普通账号的 EXE 分别在断网环境通过窗口自检，并成功用 v2 类型库导出真实 Bus／Summer 4K 静帧上滚皮肤。两个样包的 649 项文件名称与 `skin.ini` 一致，8 张键帽贴图存在最大值为 1 的通道差。全部文件通过 CRC 校验。AppImage 为 6,298,104 字节，Windows EXE 为 5,552,128 字节，清单为 `asInvoker`。候选包和日志位于 `test-results/rust-real-bundles/tpk/final/`。

## 音符配色保存与 Python 版继承

- Rust 工作台将音符大小、默认球／砖样式和颜色、各键数的逐轨样式及配色写入当前用户的 `Respect2Mania/note-design.json`。配置目录与使用引导共用。首次运行会读取 Python 版在 Linux 保存的配置文件或 Windows 的当前用户注册表。修改后将 Rust 配置完整写入并替换旧文件。 [Qt 平台配置位置](https://doc.qt.io/qt-6/qsettings.html#platform-specific-notes)
- 用 Python 实际写入 Linux 测试配置，AppImage 打开后显示原来的 73%。改成 84% 后退出并重新打开，界面仍显示 84%，球／砖颜色和 4K、8K 的逐轨配置一致。Windows 10 断网普通账号同样从注册表读到 73%，改到 84% 后重启，验证了 Rust 配置优先，再次修改到 85% 并检查持久化。测试结束恢复了注册表中的原值。
- Ubuntu 24.04 断网窗口自检通过。导出的 Bus／Summer 4K 静帧上滚皮肤与改动前逐字节相同。61 项核心测试及 13 项 GUI 测试通过。AppImage 为 6,322,680 字节，EXE 为 5,574,144 字节，Windows 清单为 `asInvoker`。候选包、截图和日志见 `test-results/rust-note-preferences/`。

## 音效库、键盘操作和 Python 导出对照

- Linux 成品实测用 Ctrl+F 搜索 Fever 的 `announcer4` 和通关的 `clear2`。方向键可以切换类别和当前预设。用 Ctrl+S 打开保存窗口后导出的三段 Ogg 与 Python 从本机游戏独立读取的素材逐字节一致。试听 `clear2` 的全准音效时，隔离的 PipeWire 输出录到了原声音频。
- 原版演示实测用 Delete 在关闭与 2/4 之间切换，用 Page Up 加到 3/4。再次关闭并打开后恢复 3/4，按 Esc 仍可暂停。单测另外覆盖了 Page Down、亮度上下限和关闭时的行为。
- Python 主分支 `a4b20d8` 与 Rust 导出的 Bus／Summer 4K 常规动画样包均通过 CRC。两份 `skin.ini` 的 57 个字段值中只有分键数的轨道光效资源名不同。抽样短键、长键头身尾和击中爆光的像素一致。键帽、判定线和血条尺寸一致，部分动画判定帧和缩放图仍有像素差异。
- Ubuntu 24.04 AppImage 和 Windows 10 普通账号的 EXE 都通过断网窗口与原版皮肤导出验证。两平台各自生成的 Bus／Summer 4K 样包与上一次同配置样包逐字节一致。AppImage 为 6,330,872 字节，EXE 为 5,582,336 字节，Windows 清单为 `asInvoker`。候选包和日志位于 `test-results/rust-python-parity/final/`。
- Windows 10 的独立普通账号再次尝试用程序目录里的 Mesa 启动官方 stable。模块加载记录显示该进程实际使用的是 `SysWOW64\opengl32.dll`。随后客户端自带的 ANGLE 创建窗口表面时仍返回 `BAD_ALLOC`。原生 Windows stable 的导入和打歌仍待验收。虚拟机网络与测试安装恢复原状。跟踪仅保留本次客户端进程的模块和图形异常，位于 `test-results/rust-python-parity/windows-stable/`。 [Mesa 程序目录部署](https://docs.mesa3d.org/drivers/llvmpipe.html) · [Microsoft DLL 装载说明](https://learn.microsoft.com/en-us/windows/desktop/Dlls/dynamic-link-library-search-order)

## 原版判定动画的取样与画质

- 用主分支 `a4b20d8` 的 Python 版对照本机全部 26 套判定。两版均导出六档判定，每档五帧，共 780 张 PNG。Rust 现在用原始透明度求可见时段，使 Bus、S20 和 Valentine 的 12 张末尾帧恢复到应取的动画时刻。
- 原尺寸贴图在烘焙时按整像素放置，让静止的细描边保持清晰。需要缩放的动画帧继续平滑采样。760 张同尺寸帧的透明度差异中位数由 2.12% 降至 0.49%。Default 和 Live 的另外 20 张帧，Python 因小数误差多出一列透明边缘。Diein 仍有少数帧存在半像素位置差。逐帧报告、测试脚本和对照图保存在 `test-results/rust-judgement-parity/`。
- 以 Bus／Summer／S21／RESPECT 4K 样包验证导入。在隔离的 Linux lazer 和 Wine 下的 stable 中，30 张判定帧均成功读取，客户端保存的 PNG 与导出包逐字节相同。
- 断网 Ubuntu 24.04 的 AppImage 通过窗口自检。Windows 10 的 EXE 在虚拟机控制台环境导出同一款 4K 皮肤，归档与 Linux 逐字节一致。Windows 普通账号本次未登录，系统拒绝启动该账号的后台任务，普通账号 GUI 与 Windows stable 仍待复验。AppImage 为 6,330,872 字节，EXE 为 5,578,752 字节，清单为 `asInvoker`。候选包及开发测试记录位于 `test-results/rust-judgement-parity/final/`。

## Windows 普通账号与原始纹理抽测

- 隔离的 Windows 10 普通测试账号验证了 `18d0841` 的 EXE。窗口、预览贴图、自定义 `.osk` 和试玩 `.osz` 自检均通过。真实 Bus／Summer／S21／RESPECT 4K 导出与 Linux 样包逐字节一致。原生 Windows osu!lazer 2026.1117.0.0 导入同一归档，其文件库中的 30 张判定帧逐张通过 SHA-256 检查。测试后已清除临时账号和副本，并恢复虚拟机网络。证据位于 `test-results/rust-windows-standard-account/`。原生 Windows stable 的游玩验收仍受此前记录的图形初始化问题影响。
- 枚举本机 13 个 Addressables 包和 `data.unity3d`，共见到 2,005 张 Texture2D 与 28,820 个 Sprite，其中 12,150 个使用紧密网格。抽查的 68 张紧密网格与 Python 版尺寸一致，46 张 RGBA 图逐字节一致，其余差异集中在低透明度与边缘像素。本次范围内的纹理使用 BC7、RGBA32、ARGB32、DXT5、RGB24、Alpha8 或 DXT1。
- 真实 DXT1 素材 `bg_title` 的内嵌图像有 1,036,800 字节，超过通用 TypeTree 解析器的单字段上限。Rust 先按类型树读取纹理元数据，再在纹理上限和序列化对象的边界内读取图像数据。验证恢复了完整的 1920×1080 图，与 Python RGBA 像素逐字节一致。此前成功解码的 86 张样本保持一致。一个 8192×8192 图集超过整图解码预算，从该图集读取的 3 张 200×200 Sprite 均成功。逐项记录位于 `test-results/rust-real-sprite-audit/`。
- 修复后的 Ubuntu 24.04 AppImage 与断网 Windows 10 普通账号 EXE 都通过窗口与导出验证。两平台的 4K 回归样包与上一候选逐字节一致。Windows 原生 lazer 再次导入并校验 30 张判定帧。9 项 Unity 适配器测试及 13 项 GUI 测试通过。AppImage 为 6,330,872 字节，EXE 为 5,588,480 字节，清单为 `asInvoker`。候选包和本轮成品验证记录位于 `test-results/rust-real-sprite-audit/final/`。

## 120 秒舞台动画的短循环导出

- 本机 GearSummer 的底饰本身使用一条 120 秒循环。启用「长饰件使用短循环」后，OSK 预览和导出按原速播放前 8 秒并回到首帧。只对超长的前景使用标准分辨率，1K–10K 的轨道几何和饰件投影保持一致。Lazer 按 60 FPS 读取连续编号的底饰帧。 [前景加载](https://github.com/ppy/osu/blob/57991d1633e33d4e63b52eda80b7f5c448c0b58f/osu.Game.Rulesets.Mania/Skinning/Legacy/LegacyStageForeground.cs) · [帧时长](https://github.com/ppy/osu/blob/57991d1633e33d4e63b52eda80b7f5c448c0b58f/osu.Game/Skinning/LegacySkinExtensions.cs)
- 用真实 Summer Gear 验证 1K–10K。样包由 4,993,289,254 字节降至 351,876,592 字节，包含七组各 480 帧的前景。ZIP CRC 通过，全部 3,360 帧的 CRC 与完整样包对应的前 8 秒一致。短循环样包在本机导出用时约 91 秒。
- Linux 的隔离 stable 在 Wine 下成功导入及校验全部 3,360 张前景图，使用该皮肤 Auto 完成 4K 对照谱，获得 1,000,000 分和 100% 准确率。Linux 独立 lazer 成功导入全部 336 张不同内容的前景贴图，选用样包后 Auto 完成 10K 对照谱并进入结算。日志、截图和样包位于 `test-results/rust-stage-animation-compat/`。
- 断网 Ubuntu 24.04 AppImage 和 Windows 10 普通账号 EXE 通过窗口自检。两平台导出的 Summer 4K 短循环样包均通过 CRC 校验，660 个归档条目的名称和 `skin.ini` 一致。480 张动画帧包含 48 张不同内容的贴图，两平台所有差异贴图的最大通道差为 1。Windows 原生 lazer 导入并逐张校验了这 48 张贴图。常规 Bus／Summer／S21 4K 回归样包与上一候选逐字节一致。AppImage 为 6,334,968 字节，EXE 为 5,587,456 字节，清单为 `asInvoker`。成品和双平台记录位于 `test-results/rust-stage-animation-compat/final/`。Windows 原生 stable 的实机验收仍待完成。

## 4K 试玩的按键反馈与小节线

- OSK 预览的按下贴图在松键后保留 80 毫秒，轨道光柱仍按自己的 250 毫秒时间衰减。试玩和试击采用相同的键帽时序。小节线以白色移动，越过判定线后继续移动并在 150 毫秒内淡出。 [lazer 键帽逻辑](https://github.com/ppy/osu/blob/3c1c96f742e7aae2ff67a7361e058fe91ca3b955/osu.Game.Rulesets.Mania/Skinning/Legacy/LegacyKeyArea.cs) · [lazer 小节线逻辑](https://github.com/ppy/osu/blob/3c1c96f742e7aae2ff67a7361e058fe91ca3b955/osu.Game.Rulesets.Mania/Objects/Drawables/DrawableBarLine.cs)
- 在隔离的 osu!lazer 2026.804.2 上用 Arcaea／Tradition 运行 4K 对照谱，流速 8.0、上滚，Auto 得到 1,000,000 分与 100.00% 准确率。判定线距舞台顶部的比例在工作台为 30.07%，在实机为 30.14%。工作台试击的按下贴图在 120 FPS 录像中持续了 18 帧，约 150 毫秒，包含试击模拟的 65 毫秒按键和松键后的 80 毫秒。隔离的 osu!stable 在 Wine 中导入同一组合的传统血条样包并核对了底饰贴图 CRC。Arcaea／Tradition 和 Bus／Summer 的 4K 上滚包均与修改前的同配置包逐字节一致。截图、录像与归档见 `test-results/rust-preview-client-geometry/`。
- Linux 离线构建通过 87 项测试，23 项需指定素材或额外环境的测试默认跳过。成品 AppImage 通过窗口自检，为 6,334,968 字节。Windows 10 断网普通账号成功启动 5,581,312 字节的单文件 EXE，并用真实素材导出 Bus／Summer 4K 上滚包。双平台 `skin.ini` 相同，585 个归档项通过 CRC，8 张差异 PNG 的最大通道差值为 1。Windows 原生 lazer 导入后核对了包中的全部 8 张键帽贴图。单文件 EXE 的清单为 `asInvoker`。Windows 原生 stable 打歌仍待验收。

## 默认音符的轨道底色与全量音符导出对照

- 用本机 Bus Gear 在工作台选择「osu! 默认」，分别给 4K 第二列和 6K 第六列设色。修复前预览有色，实际 `.osk` 对应字段为黑色。修复后 `skin.ini` 与 Python 基准 `a4b20d8` 使用相同的 RGB 值，两个键数各保留自己的底色。173 个归档条目通过 CRC，只有 `skin.ini` 改变。隔离的 osu!lazer 在 4K、6K 对照谱显示了对应底色与客户端默认音符，两个 Auto 都得到 1,000,000 分。Wine 中的 osu!stable 初次导入后，`skin.ini` 与包内逐字节一致。
- 逐套对照 85 套原版音符的 1K–10K 导出，8K 使用原版 L／R 素材。对照涵盖每列的短键、长键头身尾和全部编号帧。所有图片尺寸和序列长度一致。56,921 组去重贴图中有 55,615 组的 RGBA 逐字节一致。误差最大的 S16 贴图，归一化 alpha 误差低于 0.054%，可见区域的平均颜色误差约为 1.16／255。另用五套代表音符复验 73% 缩放。差分、截图和样包位于 `test-results/rust-note-export-parity/`。
- Linux 离线测试 88 项通过，23 项按用例默认跳过。6,334,968 字节的 AppImage 通过离线窗口自检。5,590,528 字节的 Windows EXE 在断网普通账号中通过窗口自检，执行清单为 `asInvoker`。Windows 原生 lazer 导入 Linux 工作台生成的同一份样包，全部 20 张键帽贴图通过 SHA-256 核对。逐轨配色的实机画面对照使用 Linux 客户端。Windows 原生 stable 打歌仍待验收。

## 完整舞台动画的透明留白裁切

- 超过 8 秒的导出动画按整段动画的素材范围计算左右留白，两边等量裁切，保留中心锚点和标准分辨率缩小所需的透明边缘。osu!lazer 的底饰在下落时以底部中央对齐，在上滚时以顶部中央对齐。回归测试覆盖两个锚点、侧饰叠加、原尺寸与标准分辨率的可见像素。 [lazer 底饰定位源码](https://github.com/ppy/osu/blob/57991d1633e33d4e63b52eda80b7f5c448c0b58f/osu.Game.Rulesets.Mania/Skinning/Legacy/LegacyStageForeground.cs)
- 真实 Summer 4K 与 10K 单键数样包各含 7,200 帧，对应 120 秒。两包通过全部 ZIP CRC 校验，每组 720 张不同的帧按中心放回原画布后，透明度及可见 RGB 与裁切前逐像素一致。贴图由 844×480 减至 462×480，逐张展开的 RGBA 像素量约减少 45%。4K 样包从 668,460,466 字节缩至 642,741,817 字节。10K 样包为 632,694,270 字节。
- Linux 独立 lazer 2026.804.2 成功导入 10K 样包，文件库保存的 720 张贴图均通过 SHA-256 核对。在 7 GiB 和 12 GiB 内存限制下，测试客户端都在载入谱面时被系统终止。完整 1K–10K 样包未重新执行导入和打歌验收。低内存使用场景仍可选择前 8 秒短循环。样包、截图与内存记录见 `test-results/rust-lossless-stage-trim/`。
- Wine 中的独立 osu!stable 导入 4K 样包，核对了全部 7,200 张底饰贴图的 CRC。Auto 使用该皮肤完成 4K 对照谱，得分 1,000,000，准确率 100%。
- Linux 离线构建通过 89 项测试，23 项按用例默认跳过。6,334,968 字节的 AppImage 通过断网窗口自检。最终成品导出的 Summer 4K 全长包与实机样包逐字节一致，短循环包与上一候选逐字节一致。
- 5,595,648 字节的 Windows EXE 在断网普通账号中通过窗口自检，清单为 `asInvoker`。Windows 本机导出的 Summer 4K 全长包含 7,200 张 462×480 贴图。原生 lazer 2026.1117.0.0 导入短循环包并核对了 48 张不同内容的贴图。原生 stable 在本次启动测试期间未导入短循环包。构建产物和记录见 `test-results/rust-lossless-stage-trim/final/`。
- Summer 4K 样包中，发生变化的像素集中在 228×89 的矩形内。按轨道两侧的边界统计，轨道外有 22,028 个可见像素全程静止。假设将这些像素移到静态侧饰，剩余像素落在底部 228×146 的矩形内。还需验证侧饰的锚点、缩放和图层顺序能否保留边界处的原像素。 [lazer 两侧与轨道背景源码](https://github.com/ppy/osu/blob/57991d1633e33d4e63b52eda80b7f5c448c0b58f/osu.Game.Rulesets.Mania/Skinning/Legacy/LegacyStageBackground.cs)

## 全长底饰动画的静止区域拆分

- 发行导出先按原规则选择分辨率。对最终以标准分辨率保存的长循环，再逐张核对轨道外的像素。只有远离底饰锚点、整段静止且不进入轨道的区域会移到对应的侧饰。分层后仍使用原帧号、键数配置和循环时长。两侧贴图在客户端独立缩放，接缝附近可能出现少量插值差异。 [lazer 侧饰几何](https://github.com/ppy/osu/blob/57991d1633e33d4e63b52eda80b7f5c448c0b58f/osu.Game.Rulesets.Mania/Skinning/Legacy/LegacyStageBackground.cs) · [底饰采样频率](https://github.com/ppy/osu/blob/57991d1633e33d4e63b52eda80b7f5c448c0b58f/osu.Game/Skinning/LegacySkinExtensions.cs)
- Summer 下落 4K 和 10K 的 7,200 张编号贴图从 462×480 减至 462×153，逐张核对保留区域的 RGBA 均一致。10K `.osk` 从 632,694,270 字节降至 506,558,082 字节。上滚 4K 全长及下落 4K 短循环分别与同配置的上一候选逐字节一致。
- Linux 隔离 lazer 2026.804.2 在 7 GiB 测试上限下使用 10K 全长成品跑完 130 秒对照谱，越过首轮 120 秒循环，Auto 得分 1,000,000，准确率 100%，262 连击。进程组内存峰值为 5,247,598,592 字节，约 4.89 GiB。Wine 中的独立 stable 导入下落 4K 全长样包，7,200 张贴图的 CRC 校验通过，Auto 同样得到 1,000,000 分。截图、帧检查与进程组记录位于 `test-results/rust-stage-layer-split/`。
- Ubuntu 24.04 断网构建通过 91 项测试，23 项按用例默认跳过。AppImage 为 6,343,160 字节，断网窗口自检通过。检查了旧 1K–10K 完整导出中七种布局的实际像素，各布局均存在至少 327 行可移出的静止外饰。此轮实机打歌使用 4K 和 10K 单键数样包，完整 1K–10K 整包的重新导出及客户端验收仍待完成。
- Windows 10 的断网普通账号通过 5,596,160 字节 EXE 的窗口与试玩文件自检，清单为 `asInvoker`。Windows 导出的 4K 全长包为 516,604,894 字节，7,200 张贴图均为 462×153。原生 lazer 2026.1117.0.0 成功导入该包并核对 720 张不同内容的贴图。测试账号的 Windows 首次启动设置仍覆盖桌面，本轮 Windows 测试验证了导入，实机游玩仍待完成。

## 2026-12-15 候选验收进度

以 `f331201` 构建 Linux AppImage 和 Windows EXE。应用入口、Steam 定位、Unity 资源读取、皮肤组合、两种预览、试玩、媒体、CLI 和 OSK 导出均已迁移。发行程序运行时无需 Python。全量回归曾用真实素材逐套导出 425 套组件，覆盖 1K–10K 的配置、归档及素材引用。逐套归档校验与客户端实际使用的测试范围不同。

- 对同一份 6,343,160 字节 AppImage 断网执行发行流程中的成品 CLI 自检，导出并校验 1K、4K、8K、10K。原版资源窗口、预览贴图、OSK 和合成试玩谱自检通过。Windows EXE 为 5,596,160 字节，普通账号断网实测见上节。Linux 离线构建通过 91 项自动测试，另有 23 项按环境或素材条件跳过。
- Summer Gear 全长下落 `.osk` 在 571.78 秒导出。新版为 3,927,242,514 字节，旧版为 4,993,289,254 字节。新版采用常规 ZIP，共 50,721 个条目，全部通过 CRC。十份键数配置共引用七套 120 秒动画，每套保留 7,200 帧。逐套核对 720 张不同帧，裁切后保留区域的可见像素与旧包一致。记录和样包位于 `test-results/rust-summer-all-keycounts/`。
- Linux 隔离版 osu!lazer 2026.804.2 导入这份整包，客户端素材库中的 5,040 张不同动画贴图均通过 SHA-256 核对。用整包跑完 130 秒的 10K 对照谱，跨过首轮动画循环后正常结算。Auto 取得 1,000,000 分、100% 准确率、262 连击。客户端进程组峰值 5,794,283,520 字节，约 5.40 GiB。日志和结算截图位于 `test-results/rust-summer-all-keycounts/lazer/`。
- Wine 中的隔离 osu!stable b20261118.1 用约 21 分钟处理同一份整包。客户端把皮肤设为当前皮肤，安装目录中全部 50,400 张底饰贴图通过 CRC 核对。客户端随后在进入打歌前报 `StackOverflowException`，与此前 ZIP64 样包的客户端异常一致。常规 ZIP 已通过导入与贴图完整性检查，超大整包的 stable 游玩仍未通过。记录位于 `test-results/rust-summer-all-keycounts/stable-retry/`。
- Windows 10 新建的独立普通账号通过 32 位图形探针。直接使用官方 stable 自带的 ANGLE，默认后端、D3D11 硬件后端和 D3D11 WARP 均创建了窗口表面并提交画面。官方客户端的另一个干净副本在断网时，两种 `CompatibilityContext` 设置都停在客户端更新检查。恢复网络后，官方客户端在约 80 秒的测试窗口内仍未进入主界面。Windows 原生 stable 的导入与打歌仍未通过验收。记录位于 `test-results/rust-summer-all-keycounts/windows/`。 [ANGLE Direct3D 扩展说明](https://chromium.googlesource.com/angle/angle/+/HEAD/extensions/EGL_ANGLE_platform_angle_d3d.txt)
- `f331201` 在 GitHub Actions 尚无推送工作流运行记录。GitHub 上的完整构建、审计与发行还需验收。此前 Windows 原生 lazer 和 Linux Wine stable 的常规 4K 实测见上文。

## 大型底饰动画按布局存储

- 用字节一致的素材复验 Summer Gear。50,400 个底饰帧文件有 5,040 张不同贴图，每张连续出现十帧。保留完整的 60 Hz 序列和七套 120 秒布局，将每套编号贴图放进独立子目录并改写 `StageBottom` 引用。普通规模的归档沿用原路径。
- 在 Wine stable b20261118.1 中，平铺皮肤和分目录皮肤分别从已安装目录启动，均用完整素材跑完 4K 对照谱并获得 1,000,000 分。lazer 2026.804.2 导入同样目录结构的小样包，4K 实机显示 Summer 底饰并完成 Auto 结算。 [osu!mania 底饰文件规范](https://osu.ppy.sh/wiki/en/Skinning/osu%21mania#stage)
- 冷启动打开分目录的常规 ZIP 样包，本机 Wine stable 用 156.54 秒将 50,400 帧装入皮肤目录，全部通过 CRC。先前同素材平铺包的处理耗时约 21 分钟。客户端在两次冷导入中都选中了新皮肤，随后报 `StackOverflowException`。样包、截图和日志位于 `test-results/rust-stage-folder-qa/`。
- 用当前 Rust 导出器重新从本机 DJMAX 生成 Summer Gear 的 1K–10K 全长包。归档为 3,930,454,036 字节的常规 ZIP，50,721 个条目通过 CRC。5,342 份不同的图片和其他资源与平铺包逐字节一致，`skin.ini` 只改了各布局的 `StageBottom` 路径。常规自动测试通过 92 项，23 项依赖素材或环境的测试按用例默认跳过。
- Linux 独立版 osu!lazer 2026.804.2 导入这份 Rust 成品后，素材库里的 5,040 张不同底饰贴图均通过 SHA-256 核对。10K 的 130 秒对照谱在首轮 120 秒循环之后仍然显示 Summer 底饰，Auto 得分 1,000,000、准确率 100%、262 连击。隔离客户端进程组峰值为 6,064,263,168 字节，记录包含导入和打歌。日志与截图位于 `test-results/rust-stage-folder-qa/lazer-full/`。
- 从已启动的 Wine stable 导入等效分目录样包时，也核对了全部 50,400 张已安装贴图，本轮没有取得结算画面。直接打开 Rust 成品的另一次测试停在客户端更新检查，未开始导入。原生 Windows stable 的整包测试仍待验证。
- 将七套序列的贴图换成 8×24 合成图并保留全部编号。在 14,486,569 字节的常规 ZIP 中，本机 Wine stable 用 148.42 秒安装 50,400 帧，全部通过 CRC，之后同样报 `StackOverflowException`。保留两套序列的 14,400 帧对照包在 44.11 秒完成安装及 CRC 核对，客户端正常进入主菜单并将它设为当前皮肤。包体大小不足以解释这个故障。样包和对应日志在 `test-results/rust-stage-folder-qa/count-probe/`。
- 将实际 Rust 成品的 50,721 个条目解包到独立皮肤目录，从已安装状态启动 Wine stable。4K 的 130 秒 Auto 对照谱完整结算，取得 1,000,000 分、100% 准确率、320 连击。Summer 底饰在首轮循环后仍正常显示。截图位于 `test-results/rust-stage-folder-qa/Rust-Nested-Full-120s-Rust-fresh/`。
- 提交 `cf2745e` 的候选工作流完成 Linux、Windows 和原生 Windows 成品自检。Linux AppImage 为 6,347,256 字节，glibc 基线 2.39。Windows EXE 为 5,591,552 字节，清单为 `asInvoker` 且 `uiAccess=false`。本机独立断网的 AppImage 还从真实 DJMAX 导出 4K、8K、10K 的 Summer 短循环样包，2,144 项全部通过 ZIP CRC，每套底饰保留 480 帧。CI 的 Windows 成品自检使用合成资源。 [双平台候选工作流](https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/49481370432)
- 另用 Windows 10 虚拟机新建的普通账号运行同一 CI EXE。工作台通过该账号的 Steam 注册表路径和 ACF 找到本机 DJMAX 资源的副本，真实素材列表、窗口、预览、试玩文件，以及 4K、8K、10K 短循环导出均通过。Windows 输出的 2,144 个 ZIP 条目全部通过 CRC。与 Linux 样包比较，移除测试名称后的 `skin.ini` 和 2,143 项素材路径一致。1,177 个素材文件字节相同，剩余 966 个文件的预乘 RGBA 差异最多为 8 位色阶中的 1 级。
- Windows 原生 lazer 从该 EXE 的输出导入了皮肤，96 张不同底饰贴图均与归档中的 SHA-256 相符。以这份皮肤从头跑完 4K 的 130 秒 Auto 对照谱，获得 1,000,000 分、100% 准确率、262 连击，实机确认了底饰、判定、轨道键光和球形音符。原生 stable 完成官方更新，但独立客户端启动时仍无法创建图形上下文。分别尝试了默认、兼容和进程本地的软件 OpenGL，均未开始导入。Windows 测试日志和截图位于 `test-results/rust-stage-folder-qa/windows-native/`。

## osu!stable 大包首次导入和 10K 舞台

- 在 Wine stable b20261118.1 中，28,800 张合成 PNG 全部安装并通过 CRC 后出现 `StackOverflowException`。另外两份 50,400 张对照包也复现了异常。一份只引用单张静态底饰，另一份将 `skin.ini` 放到 ZIP 末尾。两份包的所有动画帧都已安装并通过 CRC。这将故障定位到导入后的客户端处理阶段，具体调用栈尚未取得。
- 一份 12 帧的红蓝底饰样包设为 `AnimationFramerate: 6`，在 stable 录制 12 秒并取样 720 帧，完整色块持续时间的中位数是 0.1 秒，对应 60 FPS。完整导出继续保留原帧数。GUI 和 CLI 在成功导出包含至少 28,800 个 PNG 条目的皮肤时提示首次导入后退出的恢复方法。这个条数来自复现样包，客户端在其他环境中的触发条件仍待核实。对照包、录屏取样和 CRC 日志位于 `test-results/rust-stage-folder-qa/stable-frame-diagnostics/`。
- 用 Windows EXE 导出的 Summer Gear 短循环包及同一份 10K 对照谱，在 Wine stable 里对照两份皮肤。原配置拆成两个 5K 舞台并重复了边框和底饰。只在 `Keys: 10` 配置中写入 `SplitStages: 0` 后，两侧边框包住连续的十列，底饰只绘制一次。Rust 导出器现在为 10K 统一写入该字段。对照截图位于 `test-results/rust-stage-folder-qa/Summer-10K-unspecified-Diagnostics/` 和 `Summer-10K-unified-Diagnostics/`。 [osu!stable 舞台布局字段](https://osu.ppy.sh/wiki/en/Skinning/skin.ini#mania)
- 合并舞台后的 130 秒谱在 Wine stable Auto 获得 1,000,000 分、100% 准确率和 320 连击。提交 `0c46eb4` 的候选包通过 Linux、Windows 和原生 Windows 自检，AppImage 为 6,355,448 字节，EXE 为 5,593,600 字节且清单为 `asInvoker`。用该 AppImage 导出真实 Summer 4K、8K、10K 短循环包，2,148 个条目通过 CRC，三种布局各保留 480 帧，只有 10K 写入 `SplitStages: 0`。 [双平台候选工作流](https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/49490899428)

## osu!stable 结算判定图

- stable 结算页从归档根目录读取 `mania-hit*.png` 或同名动画首帧。PixelArt 的打歌动画帧直接用于结算时，较长的 MAX 百分比标签会顶到屏幕左边，部分等级还会挨到计数。对照样包将打歌贴图移入 `judgement/`，各键数用 `Hit0` 至 `Hit300g` 指向原贴图。根目录保留适合结算栏宽度的原图缩放版本。两次 Wine stable Auto 均以 100% 完成同一张 130 秒谱，缩放后的六项标签完整显示。测试截图位于 `test-results/rust-stage-folder-qa/Summer-10K-unified-Diagnostics/result.png` 和 `Summer-10K-Compact-Results-Diagnostics/result.png`。 [osu!mania 判定素材路径](https://osu.ppy.sh/wiki/en/Skinning/osu%21mania#hit-bursts)
- Rust CLI 从真实 DJMAX 导出 PixelArt 4K、10K 样包，六项打歌判定的静态图和全部动画帧与 `0c46eb4` 样包逐字节一致。结算图裁去透明边缘后等比限制在 192×32，较小的原图按原尺寸保存。工作台 OSK 预览读取各键数的打歌路径。本机 26 套判定全部通过 1K–10K 的导出、CRC 和路径校验，记录位于 `test-results/rust-stage-folder-qa/stable-frame-diagnostics/`。

## Steam 数据目录和软链接

- 用独立的临时用户目录模拟 Flatpak `data/Steam`、Snap 小写 `steam` 目录和旧 Debian 的 `~/.steam`，以只读方式引用同一套本机 DJMAX 素材。旧版在这三处均找不到游戏，修正后自动定位及枚举所得清单与显式指定本机游戏目录一致。Flatpak 的 `/run/host/` 外部库映射也通过相同检查。 [Flathub Steam 数据目录](https://github.com/flathub/com.valvesoftware.Steam/issues/480) · [Canonical Snap Steam 启动脚本](https://github.com/canonical/steam-snap/blob/main/src/desktop-launch)
- 手动传入相对路径 `steamapps` 时，修正后的定位器能沿软链接找到改名的库目录。候选包自检增加了外部 Steam 库自动定位，Linux 使用独立 Snap 目录，Windows 使用当前用户下可恢复的 `SteamPath` 测试值。实际素材检查记录位于 `test-results/rust-steam-installation/`。
- 实际安装的 Flathub Steam 在隔离用户目录完成自更新和启动。将现有 DJMAX 库只读挂载到 Steam 生成的目录后，离线运行 `9e32684` 的 AppImage，无需手动指定游戏路径即可枚举皮肤并导出 Summer／Bus 4K、10K。1,107 个归档条目通过 CRC。空白用户目录的对照测试返回未找到游戏。测试后卸载了隔离 Steam 应用和运行时，证据保存在 `test-results/rust-flatpak-steam/`。 [Flathub Steam](https://github.com/flathub/com.valvesoftware.Steam) · [双平台候选工作流](https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/49509452403)
- Ubuntu 24.04.5 虚拟机实装 Canonical 的 Steam snap（修订 289）。首次启动时生成实际 Steam 目录。随后在网络受限的同一虚拟机中，将本机 DJMAX 游戏目录只读挂载到该目录的 `steamapps/common`，保留原 ACF 的游戏 ID 和安装目录。用 `9e32684` 的 AppImage 直接启动，工作台自动载入缩略图和 4K 预览，命令行定位结果与显式传入路径的结果一致。Summer／Bus 的 1K、4K、10K 样包共 1,330 个归档条目通过 CRC。证据位于 `test-results/rust-snap-steam/`。 [Canonical Steam Snap 安装说明](https://ubuntu.com/docs/steam/howto/install/)

## Linux 用户字体和中文输入

- 在隔离的 X11 会话中隐藏常用系统字体目录，只通过 Fontconfig 提供安装于用户目录的中文字体。旧候选虽然能通过 `fc-match` 找到字体，工作台仍显示英文和方框。修正后保留简体中文界面。在同一隔离会话中用 Fcitx5 拼音输入 `zhongwen` 并提交候选，工作台搜索框显示「中文」，复制回来的 UTF-8 字节也一致。截图和记录位于 `test-results/rust-cjk-fontconfig/`。 [Fontconfig 字体与语言匹配](https://www.freedesktop.org/software/fontconfig/fontconfig-user.html)
- 将「中文皮肤」粘贴到皮肤名称并从工作台导出。生成的 `中文皮肤.osk` 含同名 `skin.ini` 配置，5 个文件通过 CRC。截图分别记录了拼音候选、提交后的搜索框和中文保存窗口。
- 提交 `0b82c60` 的 AppImage 在隔离 X11 会话重复通过以上输入和导出。该版 AppImage 为 6,355,448 字节，Windows EXE 为 5,594,112 字节，执行清单为 `asInvoker`。校验值与双平台自检记录一致。 [双平台候选工作流](https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/49499503641)
- 在没有 XWayland 的隔离 Sway 1.11 会话中，用 Fcitx5 5.1.19 提交「中文」后连接虚拟鼠标，点击皮肤名称，再断开鼠标。旧候选此时销毁了输入法连接，将下一次拼音输入当作普通字母。回移 Winit 的修复后，鼠标断开后仍能在皮肤名称中提交「测试」。工作台导出的 `测试.osk` 保留同名 `skin.ini` 和 4K、5K、6K、8K 配置，5 个条目通过 CRC。两次运行的协议日志、截图和样包位于 `test-results/rust-wayland-ime/`。 [Winit 上游修复](https://github.com/rust-windowing/winit/commit/f0a83481c233c714d061356305f89bace0106f39)
- 在无中文字体的 Ubuntu 英文工作台中，音符搜索提示的两个汉字显示为空框。修正英文提示后，用隔离字体目录复测，提示完整显示。实际皮肤列表仍可用 `brick` 筛选砖形音符。工作台 16 项测试通过。验收截图和日志位于 `test-results/rust-snap-steam/probe/`。

## Windows 中文名称和双平台实包

- 在离线 Windows 10 22H2 普通账号下使用 `82ddbf1` 的 EXE 枚举实际 DJMAX 资源、启动工作台并导出 Summer／Bus 1K、4K、8K、10K。Windows 和 Linux 样包的 1,347 个条目全部通过 CRC，文件路径一致，`skin.ini` 仅有测试名称不同。1,346 份素材中有 1,338 份逐字节一致，其余 8 张 PNG 的预乘 RGBA 差异最多为 8 位色阶的一级。
- 在相同环境用微软拼音提交了中文搜索词，也复现了清空皮肤名称时工作台即时写回建议名称的问题。`9e32684` 将建议名称改为占位提示。复测先清空旧输入，再用微软拼音输入「测试」并从工作台导出。`测试.osk` 的内部皮肤名同为「测试」，4K、5K、6K、8K 共 1,556 个条目通过 CRC。Linux 候选 AppImage 同样通过清空后重新输入的复测。 [双平台候选工作流](https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/49509452403)
- 同一 Windows 普通账号中的原生 osu!stable 曾在进入主菜单前退出或停在更新器。该次联网试验仍记录 DNS 解析失败。日志、屏幕截图和样包位于 `test-results/rust-native-win-82ddbf1/`。
- 复测确认 Windows 10 普通账号能解析官方域名并取得 HTTPS 200。使用有效 Authenticode 签名的官方 stable 安装器，补齐少数停滞的下载，按官方清单逐项核验了 15 个组件。联网时更新日志报告无需更新。默认渲染和离线兼容渲染均在 QXL 虚拟机弹出无法取得图形上下文的提示。两次均未送入皮肤或对照谱，Windows 原生 stable 的实际导入和打歌仍待验收。证据位于 `test-results/rust-native-stable-network/`。 [osu! 官方下载](https://osu.ppy.sh/home/download)

## 工作台导出进度与计时

- Rust 工作台恢复了读取素材和写入文件时的阶段提示。导出按钮下持续显示当前阶段与已用时间。使用优化构建在实际 Summer Gear 上从工作台导出 4K 静帧样包，734 项通过 CRC，界面正确显示进度和保存状态。
- 命令行 `--timings` 将阶段与耗时写入标准错误流，标准输出仍是保存路径。同配置启用和关闭计时的样包逐字节一致。Linux 上以真实 Summer Gear 和 Summer 音符导出 4K、10K，120 秒完整动画耗时 231.81 秒，其中渲染原版饰件 50.76 秒、生成 Mania 舞台 176.35 秒、写入 OSK 3.72 秒。8 秒短循环和静帧底饰分别耗时 66.93 秒和 16.40 秒。样包、日志与截图位于 `test-results/rust-export-timings/`。

## 舞台贴图并行生成

- `dbfe23a` 对不同的舞台帧并行执行合成、缩放和 PNG 编码，按原帧顺序写回并应用分辨率回退。最多四个处理线程，图像尺寸较大时会限制并行数。图像和时序规则保持一致。
- 在同一台 Ryzen 5 5600 上，将两版进程都限定在同一组四个物理核心。Summer 4K／10K 完整 120 秒包的总耗时从 189.93 秒降到 151.92 秒，舞台生成从 146.72 秒降到 106.93 秒，峰值常驻内存增加约 17 MiB。Bus 4K／8K 的上滚和侧饰动画导出从 52.44 秒降到 27.66 秒，峰值常驻内存增加约 75 MiB。两组样包均与旧版逐字节一致。单核导出的 Summer 4K／10K 短循环样包也与基准一致。计时、校验及复跑脚本见 `test-results/rust-stage-parallel/`。
- Linux 核心测试通过 72 项，覆盖并行任务期间的分辨率回退和帧顺序。Windows GNU 核心编译通过。Linux AppImage 为 6,375,928 字节，Windows EXE 为 5,602,304 字节，清单为 `asInvoker` 且 `uiAccess=false`。双平台候选包的成品自检通过。 [GitHub Actions 候选构建](https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/49521551419)

## Linux 移动盘保存

- 在私有挂载命名空间中用旧版重现了 exFAT 的导出失败。Linux 改用同目录原子重命名，目标已存在时保留原文件。应用复用 GUI 已有的 Rustix 版本，在 Linux 核心中启用文件系统与标准库接口。 [Linux 重命名接口](https://man7.org/linux/man-pages/man2/rename.2.html)
- 普通用户在实际挂载的 exFAT 和 FAT32 测试卷上保存了中文文件名的 `.osk` 和 `.osz`，归档均通过 CRC。两个卷上的同名文件保护和双进程并发导出均通过，原文件哈希保持一致，无残留部分文件。工作台在 exFAT 上导出了真实 Bus 4K 样包，1,140 个条目通过 CRC。验证日志与截图位于 `test-results/rust-linux-removable-export/`。
- 提交 `7548c05` 的 Linux AppImage 为 6,371,832 字节，Windows EXE 为 5,604,352 字节，双平台成品自检通过。将同一 CI AppImage 放入断网命名空间，使用普通用户导出到 exFAT，结果与源码构建的同配置样包逐字节一致。 [双平台候选构建](https://github.com/Fuck-GH-Admin/Respect2Mania/actions/runs/49523912020)

## 工作台预览切换

- 在隔离的 Linux 桌面中用真实 Bus Gear 和 Tradition 音符检查 4K。等原版舞台完整显示后回到 OSK，旧版在回切后约 2.5 秒内打开 DJMAX 资源包 91 次，首次截图只显示轨道和音符。修正后同样操作期间打开次数为 0，回切约 0.45 秒的截图已显示完整舞台。完成加载且估算图像内存不超过 64 MiB 的预览暂停后可复用。仍在加载或超过预算时会停止后台动画任务，并在预算允许时保留上一次画面。
- 从独立 BGA 播放页返回时也复用了已加载的 4K 舞台，期间没有重新打开游戏资源包。在原版预览页将 OSK 键数从 4K 改为 8K，回切后保留原画面，待资源就绪后显示八条轨道和对应键位。
- 工作台通过 17 项测试，涵盖预览暂停、缓存预算及部分加载失败后的重试状态。核心 72 项测试通过。修正前后从真实 DJMAX 导出的 Bus／Tradition 4K、8K 静帧样包逐字节相同，1,103 个条目通过 CRC。复测脚本、截屏和打开文件记录见 `test-results/rust-preview-return/`。

## 导出期间关闭窗口

- 在隔离 Linux 桌面用真实 Bus 和 Tradition 导出 4K 时，旧版收到窗口关闭请求后退出，留下 1,150,341 字节的 `.partial` 文件。修正版在保存期间收到两次关闭请求，均保留窗口和导出任务。保存成功后再次关闭，窗口正常退出，1,140 个归档条目通过 CRC，整个 `.osk` 与旧版正常完成的同配置导出逐字节一致，输出目录没有残留部分文件。
- 将文件同步阶段延长 6.5 秒，以同样方式在写入 4K 对照谱时关闭窗口。修正版保存完整 `.osz`，三个归档条目通过 CRC。工作台 17 项单元测试通过。复测脚本、截图与调用记录位于 `test-results/rust-export-close/`。

## DJMAX 原版预览的连击动画

- 工作台从连击预制体读取数字图集、标题贴图、原分组与变换、颜色和透明度曲线。原版预览的连击可独立调整高度、前置、后置和隐藏。Linux 隔离窗口用 Bus／Tradition 验证两次试击显示 RESPECT 字形的 2、右键断连消去当前数字、切换 PixelArt 后按新款式显示。打歌演示也显示了 PixelArt 连击。
- 从本机安装读取了 29 套连击样式。对每套在 62.5、200、500 和 800 毫秒取样，与 `main` 的 Python 实现比较，共 116 帧。480×270 画面中的可见边界最大相差 1 像素，两版透明度逐像素取最小值与最大值的和之比最低为 97.54%。合成 UV 翻转样本通过，29 套逐款导出的 `.osk` 修正前后逐字节一致。样帧、比较数据和实机截图位于 `test-results/rust-original-combo/`。
