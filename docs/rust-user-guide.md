# Rust 工作台使用手册

Respect2Mania 从本机 DJMAX RESPECT V 读取皮肤素材，生成 osu!mania 可以导入的 `.osk` 文件。下图取自 Rust 工作台 v0.1.11，演示使用的是内置自定义音符。

## 首次打开

使用引导会高亮当前步骤对应的控件，可以直接操作它们。点 `Back` 返回，点 `Next` 继续，点 `Skip` 或按 Esc 随时退出。完成或跳过后，程序会记住选择。以后点顶部 `Getting started` 可从头查看。

![首次启动引导高亮 Steam 自动定位、选择目录和路径输入](images/rust-quickstart-guide.webp)

1. 启动时会读取 Steam 库配置，找到游戏后自动加载默认皮肤组合。点 `Auto detect` 可重新查找，也可点 `Choose folder…` 浏览 DJMAX 安装目录、`StreamingAssets/aa` 目录或 Steam 目录。已经复制路径时，可以直接粘贴到输入框并点 `Load path`。
2. 在左侧选 `Notes`、`Gear`、`Judgement` 或 `Combo`，单击缩略图就能切换素材。用 `‹` 和 `›` 可切换上一款和下一款。音符可以按名称或「球」「砖」搜索，也可以组合输入，例如 `TAPSONIC 球`。`Custom notes` 使用内置音符，`osu! default` 将该组件交给 osu! 自己显示。
3. 在中间点 `OSK preview` 检查 osu!mania 布局。`DJMAX preview` 显示原版素材在舞台上的呈现。
4. 在右侧底部的 `Export modes` 勾选键数，可同时选择多个。
5. `Skin name` 默认随已选组件更新，可以手动修改。点 `Export skin .osk…` 选择保存位置。保存窗口会填好文件名，也允许单独改文件名。用 osu! 打开生成的文件。

![Rust 工作台的保存窗口显示目的目录、默认皮肤文件名和保存按钮](images/rust-quickstart-export.webp)

## 预览和试玩

- `OSK preview` 中的 `Practice` 使用预览旁显示的键位。右侧 `Preview / practice keys` 决定试玩键数。`Scroll speed` 使用 osu!lazer 的 1.0–40.0 刻度，默认 8.0。音频设备无法启动时，试玩会以静音模式继续。点 `Stop` 或按 Esc 可结束试玩。
- 点 `Test hit` 可直接试击中间一列。点击轨道可检查该列的键帽、光柱、爆光和判定图，按住 Shift 点击可查看 200 判定。右键点击会模拟漏键和断连，可以用来检查所选 Gear 血条的填充位置。正式试玩每次收到判定后会在舞台下显示提前或延后的毫秒数。
- 切换素材、键数或滚动方向时，旧画面会保留到新舞台和音符可以一起显示。等加载提示结束后再试击预览中的轨道。素材读取失败时，可以点 `Retry preview` 重试。
- `Save comparison chart .osz…` 可以保存当前预览键数的对照谱。用同一份 `.osk` 和 `.osz` 在隔离的 osu! 安装中核对键数、滚动方向、判定线与光效。独立测试客户端的运行方式见[项目说明](../README.md#独立-osulazer-测试客户端)。
- `DJMAX preview` 支持 4B、5B、6B 和 8B。点 `Play demo` 查看一段包含短键、长键、变速和侧轨的演示。点击舞台查看击键反馈，按住 Shift 点击舞台左侧或右侧可分别查看 FAST 和 SLOW。8B 可按住 Ctrl 点击左右侧查看 L／R。

## 导出选项

- `Size %` 同时调整短键和长键，100% 使用默认大小。`Per-lane palette` 可给当前键数的每条轨道设置底色和音符色。内置音符还可以分别选球或砖。
- 左侧、右侧和底部饰件默认跟随 Gear。开启 `Unbind decorations` 后可分别选择来源或关闭，DJMAX 预览、OSK 预览和导出共用选择。取消勾选可恢复绑定。`Include stage decorations` 控制是否使用饰件，`Animate side decorations` 控制导出时是否保留侧饰循环帧。
- `Hit explosions` 控制击中爆光，`Stage lights` 控制按住键时的光柱。Coolbomb 默认跟随音符，有同名素材时会用到它。开启 `Choose Coolbomb separately`，可在左侧 `Coolbomb` 里选用其它素材。清空独立选择后，osu! 使用自己的爆光。取消勾选可恢复跟随音符。
- `Use DJMAX L/R artwork in 8K` 默认关闭。开启后，OSK 预览与导出把 DJMAX 8B 的 L／R 贴图放在 8K 的最外两列，仍然使用八条等宽轨道。
- `Use Gear health slot (lazer)` 将 osu!lazer 的实时血量填到 Gear 血槽。为 osu!stable 导出时取消勾选，使用舞台侧边血条。常规单舞台 10K 需要 osu!lazer。
- 连接游戏时会读取 Fever 和 Clear 预设，并选中游戏默认音效。可按事件试听，也可以将任一项设为 `None`。导出时，所选预设的本机 Ogg 写入皮肤。点 `Rescan local sound packs` 可重新读取音效目录。

## 命令行

发行程序接受原有的 `--list` 和 `--output` 参数。省略 `--game` 时，从 Steam 查找 DJMAX。单独传入 `--game` 可直接打开指定安装位置的工作台。

```sh
./launch.sh --list
./launch.sh --output 'Summer 4K-8K.osk' --note NoteSummer --gear GearBus --coolbomb follow --modes 4 8
```

Windows 可将 `./launch.sh` 换成本地 EXE 路径，Linux 也可直接运行 AppImage。`--output` 接受 `.osk` 路径或现有目录，`--name` 可覆盖皮肤名称。用 `--help` 查看逐组件参数。`--note custom` 选用内置音符，`--note none` 让 osu! 使用自己的音符。为兼容原有脚本，`--output` 缺省仍选用 Tradition 的 Coolbomb，指定 `--coolbomb follow` 可跟随所选音符。

后续调整控件名称或位置时，同步更新这里的步骤、版本和两张工作台截图。
