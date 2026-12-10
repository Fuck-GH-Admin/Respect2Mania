从本机 Steam 安装读取 DJMAX RESPECT V 皮肤，并导出 osu!mania 的 4K、5K、6K 和 8K OSK。

- 窗口右下角显示版本号，提供 GitHub 仓库和「反馈问题」入口。
- Gear、音符、连击和判定可按原素材缩略图选择。音符支持搜索「球」和「砖」。
- OSK 预览可试玩短键、长键和变速，并保存与试玩一致的 `.osz` 对照谱。osu! 流速沿用 lazer 的 1.0–40.0 刻度，支持上滚和下落。
- 导出保留原音符帧、击键效果、Gear 血条及连击字形。连击计数与动画由 osu!mania 播放。
- 可选导出动态侧饰，同一套边框和饰件的编号帧可在不同键数间共用。选中的 Fever 与 Clear 音频可在 OSK 内的 `respect2mania/sounds/` 试听。

Windows x64 下载 EXE 后直接双击，应用以当前用户身份运行。Linux x86_64 下载 AppImage，赋予执行权限后打开。系统缺少 FUSE 时，可加参数 `--appimage-extract-and-run`。

下载包包含转换工具及其依赖。运行时从你的 Steam 安装读取所选游戏素材。

遇到问题时，可附上应用版本、操作系统和复现步骤。 [GitHub Issues](https://github.com/Fuck-GH-Admin/Respect2Mania/issues)
