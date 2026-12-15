# Respect2Mania

浏览本机 DJMAX RESPECT V 的 Gear、音符、连击、判定、Fever 音效和 Clear 音效。将 Gear、音符、连击字形、判定及击键素材导出为 osu!mania 的单舞台 OSK 皮肤，支持 1K 到 10K。所选 Fever 和 Clear 原音也可随包保存。

谱面时钟、长键与 Gear 动画怎样影响 OSK 导出，见[谱面播放与皮肤导出](docs/谱面播放与皮肤导出.md)。

## 下载与运行

在 [GitHub Releases](https://github.com/Fuck-GH-Admin/Respect2Mania/releases/latest) 下载最新稳定版本。

- **Windows x64** 双击 Respect2Mania-windows-x86_64.exe。应用以当前用户身份运行。
- **Linux x86_64** 给 Respect2Mania-linux-x86_64.AppImage 添加执行权限后运行。没有 FUSE 时，可在终端追加参数 --appimage-extract-and-run。

程序通过 Steam 的 libraryfolders.vdf 与 appmanifest_960170.acf 定位游戏。Windows 从 Steam 注册表项找客户端，Linux 检查常见原生、Flatpak 和 Snap 位置，也支持额外磁盘上的 Steam 库。可直接选择游戏目录、aa 目录或 Steam 安装目录。

窗口顶部可查看版本号、打开仓库或反馈问题。提交问题时可附上版本号、操作系统和复现步骤。 [GitHub Issues](https://github.com/Fuck-GH-Admin/Respect2Mania/issues)

## 快速上手

Rust 工作台的操作、命令行示例和配图见[使用手册](docs/rust-user-guide.md)。Linux 与 Windows 的构建和依赖审计见 [Rust 发行构建](docs/rust-distribution.md)。

首次打开会出现使用引导。高亮框指向当前步骤用到的控件，可以直接操作。用「上一步」和「下一步」浏览，点「跳过」跳过。点顶部的「使用引导」可以重新查看。

![首次启动引导高亮游戏定位控件](docs/images/rust-quickstart-guide.webp)

1. 等 Steam 自动定位，或点「选择目录…」指定 DJMAX 的安装位置。
2. 在左侧单击音符、Gear 等组件的缩略图。点「OSK 预览」检查 osu!mania 布局。
3. 勾选键数并点「导出皮肤 .osk…」。保存后，用 osu! 打开 `.osk` 文件。

![OSK 保存窗口显示导出名称与目录](docs/images/rust-quickstart-export.webp)

## 选择和导出

1. 左侧的「音符」、「Gear」、「判定」和「连击」可切换素材分类。点击缩略图选中款式，也可用 `‹` 和 `›` 翻选。Coolbomb 默认跟随音符，开启「单独选择打击爆光」可单选。右侧可选择 Fever、Clear 音效并按事件试听。
2. 左侧、右侧和底部饰件默认跟随 Gear 一起切换。在右侧开启「取消绑定饰件」，可以留在 DJMAX 预览里分别替换三处饰件。混搭沿用各饰件在原预制体里的尺寸和位置，分数、键光与 SIDE TRACK 继续来自所选 Gear。
3. 勾选要导出的键数并导出 OSK。皮肤和文件默认按「Gear + 音符 + 判定 + 连击」命名，名称栏和保存对话框都可以修改。osu! 会按目标客户端的判定规则游玩。

导出默认勾选 4K、5K、6K、8K，可以另外勾选 1K、2K、3K、7K、9K 和 10K。新增键数从 DJMAX 普通按键的贴图重排，奇数键布局会使用 5B 的中键素材。DJMAX 的 SIDE TRACK 只在原版预览出现，Gear 左右饰件仍可以随包导出。osu!stable 和 osu!lazer 都可以在原生 10K 谱面上使用导出的单舞台布局。 [osu!stable 舞台布局字段](https://osu.ppy.sh/wiki/en/Skinning/skin.ini#mania) · [lazer 单舞台定义](https://github.com/ppy/osu/blob/master/osu.Game.Rulesets.Mania/ManiaRuleset.cs)

8K 默认用 6B 普通键素材排成八条等宽轨道。勾选「8K 使用 DJMAX L／R 素材」可将 8B 的两侧大键贴图用在最外两列，osu!mania 的列宽和输入规则照常。命令行用 `--djmax-8k-lr` 打开此选项。无键帽的 Gear 会使用透明键帽；带按下贴图的 Gear 会保留对应反馈，并按重排后的列宽缩放。 [lazer 普通列与特殊列](https://github.com/ppy/osu/blob/master/osu.Game.Rulesets.Mania/Beatmaps/StageDefinition.cs)

音符、Gear、判定和连击的列表会逐步显示原素材缩略图。音符名称旁的「球」「砖」按普通轨道短键的可见轮廓区分。「球」也包含星形、猫脸等紧凑图案，「砖」包含横向造型。搜索可以输入「球」「砖」，也可以组合名称，例如 `TAPSONIC 球`。

右侧「音符大小」可从 50% 调到 100%，同时调整短键和长键。100% 使用原始大小。轨道宽度和判定线位置由现有布局决定。「逐轨配色」可按键数分别调整每列的轨道底色和音符色。

音符库内置「自定义音符」。可分别设置球和砖的默认颜色，每列也能单独选择球或砖并覆盖颜色。套用后可在 OSK 预览里试玩。编辑逐列颜色时，在色块上点右键可恢复默认。

解开导出的 `.osk` 后，可在 `skin.ini` 的注释里找到 Respect2Mania 的项目地址。

所选连击款式从 DJMAX 原图集提取 0 至 9，写入 osu! 的连击字体配置。导入后由 osu!mania 的计分系统和 HUD 负责连击、断连和动画。切到「OSK 预览」可用「试击」观察数字，右键试断连。命令行可用 `--combo ComboPixelArt` 选择款式，或用 `--combo none` 沿用客户端的默认字形。 [osu! 皮肤配置](https://osu.ppy.sh/wiki/en/Skinning/skin.ini#fonts) · [osu!mania 连击计数器](https://github.com/ppy/osu/blob/master/osu.Game.Rulesets.Mania/Skinning/Legacy/LegacyManiaComboCounter.cs)

预览默认使用 DJMAX 预制体的坐标和图层顺序。「打歌演示」展示普通长键、连击、左右 SIDE TRACK、分数、RATE，以及 Fever 蓄力、升到 ×5 和续期的过程。Fever 的触发和续期会播放所选的本机原音效，音效行可切换静音。Gear 的节拍剪辑随小节播放。「试击」或点击轨道可单独检查按键反馈，按住 Shift 点击试普通判定，右键试断连。8B 可按住 Ctrl 点击画面左半或右半查看 L／R 反馈。停止演示后可点击「Fever」直接取样倍率和原动画，Racing 还能取样 ×5 续期闪烁。「OSK 预览」用于核对目标客户端的布局。

在 DJMAX 预览里可直接选择 SIDE TRACK 警示的全部、仅面板、仅灯光或关闭。位置数字调整文字面板的高度。「侧轨颜色」可以输入自定义颜色。8B 另有 L／R 颜色，红、绿、蓝、黄使用游戏原始贴图，也可以选自定义色。

右侧「预览画面」可关闭 BGA 或选四档亮度，也可单独调整 Gear 透过率。与原版一致，0% 到 50% 淡出黑色罩层，50% 到 100% 淡出轨道底图。演示使用本机《glory day》的 10 秒原版 BGA 片段。启用时先显示开场并淡入 Gear，背景与音符共用时间轴。聚焦轨道时可用 Del 开关背景，用 Page Up／Down 调亮度。

「开场键位提示」默认开启，展示当前键数的 DJMAX 默认键位和原版两秒退场动画。5B 的 D 与 L 共用中间轨，8B 单独显示 L／R，四种键数都显示左右 SIDE TRACK。

同一栏的「FOG 雾效」默认关闭。开启后使用所选 Gear 的原粒子贴图和动画曲线。打歌演示暂停时，雾效会随画面一起停在当前帧。

「DJMAX 速度」在 1.0 到 9.0 之间以 0.1 调整打歌演示的音符滚动，默认 6.0。有速度显示的 Gear 会更新底部的原版数字。触线、判定和连击时刻跟随演示原有时间轴。 [DJMAX 速度设置](https://store.steampowered.com/news/posts/?appids=960170&enddate=1600943834&feed=steam_community_announcements)

「时机」可同屏切换 FAST／SLOW 文字、判定条、双显示、隐藏或后置。旁边可选择 NORMAL、HARD 和 MAX 的刻度规则。「位置」使用实机的 −6 至 +8 档，正值向上。按住 Shift 点击左半边或右半边可分别试 FAST 和 SLOW。「键光」有全高、半高、四分之一和关闭四档。

打歌演示使用所选音符皮肤的小节线素材。音符、Gear 节拍和小节线跟随同一个谱面时钟。第 4 秒从 120 升到 180 BPM，约第 6.67 秒回到 120 BPM，两个变速点都在长键中。长键头贴住判定线，尾身按剩余谱面距离缩短，最短长度取自所选皮肤。尾判定结算分数后，剩余连击在谱面经过尾端时补齐。

判定使用原预制体的颜色和动画曲线。Gear 的 Fever 片头可以按原绑定淡出并恢复分数，RATE 随独立的组件显示。血条跟随试击和打歌演示，使用所选 Gear 的原图和填充、受击、回升动画。演示中的血量增减为实机取样后的近似值。

「DJMAX 原版预览」中的连击、判定和 Fever 各有一行控件，可分别设置前置、后置、隐藏与高度。连击数字和标题按所选款式的原动画播放，高度沿用原版档位。Fever 升档会播放原版烟雾，×4 起叠加火焰。隐藏 HUD 后仍可观察两侧的特效与滚动装饰。

演示中点击「暂停」会结束当前 Fever，保留已攒蓄力、分数和连击。「继续」使用从本机游戏读取的 3、2、1 倒数和原环形动画，倒数结束后按普通倍率计数。使用过续玩会在最终得分扣 10,000 分。开启 BGA 后，背景随演示谱的起播事件开始，在暂停和续玩倒数中保持原帧。 [DJMAX 2.0 更新公告](https://store.steampowered.com/news/posts/?appids=960170&enddate=1715061613&feed=steam_community_announcements) · [谱面与 BGA 时间关系](docs/谱面播放与皮肤导出.md#谱面声音与-bga-的对齐)

常规演示约第 6 秒展示漏接普通长键后补按。约第 46 秒显示漏按 SIDE TRACK 的 MAX 1% 和保持中的 Fever。随后展示两种长键尾端失误。提前松手触发 BREAK 时，剩余尾身沿谱面继续下落。按过判定窗口出现 MAX 1% 时，击键光效结束，按键灯亮到实际松手。连续低判定还会让判定条重新拉宽。

顶部可切换常规、全连、全准和失败演示。全连和全准在最后一个音符后播放原版轨道特效，匹配所选 Clear 音效中对应的 MAX COMBO 或 PERFECT PLAY。随后播放从本机图集读取的 STAGE CLEAR 标题转场。演示成绩页依次显示判定分布、准确率、滚动得分、原版 S／A／B／C 旋转评级和十字闪光。全准另有原版 PERFECT PLAY 徽标和两组金色粒子。可在同一屏查看最高连击与断连次数，点击「重播」再看一遍。

失败演示在连续漏键耗尽血量后播放本机的 GAME OVER 视频和失败音频，3 秒后可在同一屏重播。

OSK 预览的「下落」和「上滚」也决定导出的舞台布置。上滚时底饰正向移到顶部，osu!stable 会读取包里的上滚设置。在 osu!lazer 中，到 osu!mania 规则设置选择与样包相同的滚动方向。默认导出使用静态侧饰，开启「侧饰动画」后也会播放选中侧饰的循环帧。角色等跨过轨道外沿的侧饰会完整合成到舞台前景。命令行用 `--animate-sides` 开启动态侧饰，用 `--upscroll` 导出上滚布局。 [osu!mania 皮肤格式](https://osu.ppy.sh/wiki/en/Skinning/osu%21mania#stage) · [osu!stable 方向字段](https://osu.ppy.sh/wiki/en/Skinning/skin.ini#mania)

「底饰动画」默认开启。关闭后，OSK 预览和导出使用底饰第一张可见帧。命令行用 `--static-bottom`，可以与动态侧饰一起使用。

开启「长饰件使用短循环」可减轻 osu! 加载大型皮肤时的内存压力。超过 8 秒的舞台动画会以标准分辨率循环前 8 秒，OSK 预览采用同样的时长。命令行用 `--short-stage-loop`。

底饰帧很多、同时使用多种舞台布局时，导出会给每套动画单独使用一个子目录，沿用原来的帧顺序和循环时长。工作台和命令行会在导出含大量贴图的包后给出提示。若 osu!stable 首次导入后退出，重开客户端并选择刚导入的皮肤。

右侧「导出设置」可单独关闭「击中爆光」和「轨道键光」。前者控制短键、长键击中的 Coolbomb，后者控制按住键时亮起的光束。默认两项都开启，可先在「OSK 预览」里点「试玩」比较效果，再导出。关闭时包内会写入透明贴图，防止 osu! 补回默认光效。命令行分别用 `--no-hit-explosions` 和 `--no-stage-lights`。 [osu!mania 光效素材](https://osu.ppy.sh/wiki/en/Skinning/osu%21mania#lighting)

各键数共用同宽的外框和统一的纵向投影。导出按场景中饰件的实际范围取样，带普通和 `@2x` 贴图，同布局的键数共用一组帧。超长循环若因双分辨率贴图需要使用 ZIP64，导出会以普通分辨率保留全部帧。Gear 的光柱沿用原精灵和逐列颜色，原版只靠光柱反馈的轨道使用透明键帽。节拍饰件以 120 BPM 为导出参考。混搭时会对齐各子动画的循环接缝，长周期动态侧饰需要较多编号帧。 [饰件播放与取样](docs/谱面播放与皮肤导出.md#用原版控制器决定导出取样)

「OSK 预览」按 osu!lazer 的舞台图层、贴图尺寸和 `HitPosition` 绘制。下落的音符以前缘到达判定线为击键提示。选用 Gear 时，判定高度按 DJMAX 可见画面投影，底饰和键数不会改变它。窄轨道居中。键帽保留原始形状和高低错落，只有宽度超过轨道的素材才等比缩小。切换键数、方向或皮肤时，旧画面会保留到新素材就绪。

「Gear 原位血条（lazer）」默认开启。OSK 预览和 osu!lazer 都把实时填充放进所选 Gear 的原血槽，Bus 保留左侧竖条，Arcaea 保留双侧轨。拆开饰件后如果换掉了血槽所在饰件，导出会用所选 Gear 的原填充图显示传统血条。给 osu!stable 导出时关闭此选项，命令行用 `--legacy-health`。血量增减继续由 osu!mania 计算。 [lazer 血条实现](https://github.com/ppy/osu/blob/3c1c96f742e7aae2ff67a7361e058fe91ca3b955/osu.Game/Skinning/LegacyHealthDisplay.cs) · [osu! 血条规范](https://osu.ppy.sh/wiki/en/Skinning/Interface#scorebar)

在「OSK 预览」里用键数下拉菜单选 1K–10K。点「试玩」，用舞台下方显示的 osu!lazer 默认键位打一段有短键、长键和变速的测试谱。可以设置滚动方向和速度，按 Esc 结束。末尾显示上一次有效击键或松手的早晚偏差。「保存对照谱」将同一谱面和音频写成 `.osz`，可与导出的 `.osk` 一起放进独立 osu!lazer。对照时选择同样的键数、方向、速度和键位，并把规则设为无模组。工作台采用该谱的 OD 5 判定窗，音频输出的延迟还取决于本机设备。 [独立 osu!lazer](#独立-osulazer-测试客户端)

「osu! 流速」使用 lazer 的 1.0–40.0 刻度，可按 0.1 调整，默认 8.0。鼠标悬停可查看基准滚动时间。流速是游玩设置，导入皮肤后可在 osu!mania 规则设置中填入同样的值。Bus 车身上的 `SPEED` 是 DJMAX 的游戏内读数，在原版预览中随「DJMAX 速度」更新。 [osu!lazer 的滚动设置](https://github.com/ppy/osu/blob/master/osu.Game.Rulesets.Mania/Configuration/ManiaRulesetConfigManager.cs)

导入 OSK 后，判定窗口、长键判定、计分和输入由 osu!mania 控制。音符尺寸、轨道宽度、判定线高度和光效会改变视觉对齐与读谱感受。对照两个皮肤时，可以用同一张谱和相同的流速、键位及模组。 [osu!lazer 判定窗口](https://github.com/ppy/osu/blob/master/osu.Game.Rulesets.Mania/Scoring/ManiaHitWindows.cs) · [osu!mania 皮肤配置](https://osu.ppy.sh/wiki/en/Skinning/skin.ini#mania)

预览只生成当前查看的键数。勾选右侧的导出键数后，预览可以继续播放，保存时会生成所有勾选的配置。

## 从源码运行和验证

在 `dev` 分支直接从 Rust 源码运行工作台。Linux 使用 `./launch.sh`，首次运行会准备固定版本的 miniaudio 和 FFmpeg。Windows 准备开发工具及媒体构建目录后运行 `launch.cmd`。脚本可接收工作台的命令行参数，例如 `./launch.sh --version`。依赖和编译步骤见 [Rust 发行构建](docs/rust-distribution.md)。

历史 Python 版可在 `main` 分支使用原来的启动脚本。下方保留 Python 回归命令，供对照 Rust 的输出。

### 独立 osu!lazer 测试客户端

在 Linux 的项目目录运行下面任一条命令。第一条只打开测试客户端。第二条打开测试端并导入皮肤，也可以传入 `.osz` 测试谱。如果打算在另一个终端继续导入，等测试端进入主菜单后执行第二条即可复用当前窗口。

```bash
./scripts/run_osu_test.sh
./scripts/run_osu_test.sh '/路径/导出的皮肤.osk' '/路径/测试谱.osz'
```

脚本需要 Bubblewrap（`bwrap`），支持 X11 和 Wayland。测试端启动项目内的独立 osu!lazer 程序，离线运行，可以和日常 osu! 同时打开。程序、皮肤、谱面、设置和成绩保存在 `test-results/isolated-osu/`，文件导入和端口也各自独立。传给脚本的导入文件会先复制一份，原包保留。

新环境首次启动时，从官方发行页下载 `osu.AppImage`，然后用 `RESPECT2MANIA_OSU_APPIMAGE='/路径/osu.AppImage' ./scripts/run_osu_test.sh` 安装项目专用副本。之后直接运行脚本即可。无桌面截图可用 `env -u WAYLAND_DISPLAY xvfb-run -a ./scripts/run_osu_test.sh`。 [osu!lazer 官方发行页](https://github.com/ppy/osu/releases)

### 导出与回归测试

导出时会把所选的 Fever、MAX COMBO 和 PERFECT PLAY 原 Ogg 放在 `.osk` 的 `respect2mania/sounds/` 下，可以解包试听。在终端可给工作台传入 `--list` 查看款式，再用 `--fever-sound`、`--clear-sound` 指定。osu!mania 的游玩和结算音效继续使用自身的声音触发规则。 [皮肤音效规格](https://osu.ppy.sh/wiki/en/Skinning/Sounds#game-screens)

```bash
python -m pip install -r requirements.txt
python -m unittest discover -s tests -v
python -m scripts.verify_source_preview --report test-results/source-preview.jsonl
python -m scripts.verify_installed_skins --report test-results/installed-skins.jsonl
```

本机全量验证会重新打包每个可导出皮肤，检查 1K–10K 的引用、PNG 与 ZIP，逐字节验证随包音效，并读取目录中的其他皮肤素材。源预览验证继续按 DJMAX 的 4B、5B、6B、8B 读取，也会解码两类音效，可通过 `--category sound` 单独运行。JSONL 报告保存在给定位置。需要指定安装位置时可加 `--game`。测试用皮肤和游戏资产从本机读取。

## 构建

[GitHub Actions 工作流](.github/workflows/release.yml) 构建 Rust 单文件发行包，并在 Linux 和 Windows 上运行成品验收。Windows 步骤也检查 PE 清单中的 `asInvoker` 和 `uiAccess=false`。与工作台版本匹配的 `v` 标签通过两平台检查后会生成发布草稿，附带对应的 FFmpeg 源码与编译设置。打标签前更新 [发行说明](packaging/release-notes.md)，把安装与使用步骤维护在 README 和工作台手册。

用成品核对真实安装和快速上手步骤。控件变化时，用 Rust 工作台更新 `docs/images/` 中的引导和保存窗口截图，截图里使用通用目录。Steam 无法自动定位时可用 `--game '/路径/DJMAX RESPECT V'` 指定位置。

本地复现步骤见 [Rust 发行构建](docs/rust-distribution.md)。发行包内含工作台和依赖的许可证。
