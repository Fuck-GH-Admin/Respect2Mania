## Rust 工作台

- 工作台、Steam 定位、原素材读取、预览、试玩、音效和 OSK 导出已迁移至 Rust。Linux 和 Windows 各自提供单文件程序，Windows 使用当前用户权限。
- 启动时从 Steam 读取安装位置和默认皮肤组合。单击缩略图即可切换，快速选择按最后一次操作生效。更新了首次启动引导和使用手册配图。
- 保留 1K–10K 导出、逐列配色、音符缩放、左右和底部饰件混搭。8K 默认使用八条普通轨道，最外两列可选用 DJMAX L／R 贴图。

## 预览与导出

- osu!mania 预览贴合导出判定线位置。接住长键后，中段从判定线处裁切。键光在松手后收缩淡出，可以直接点击轨道试击。
- Coolbomb 默认跟随音符，可独立选择。击中爆光和轨道键光分别开关。保留 Gear 血槽和 osu!stable 传统血条选项。
- 命令行兼容 `--list`、`--game` 和 `--output`。两平台的发行构建会用同一份合成目录验收成品，并附上对应的 FFmpeg 源码及编译设置。

[使用说明](https://github.com/Fuck-GH-Admin/Respect2Mania#readme) · [反馈问题](https://github.com/Fuck-GH-Admin/Respect2Mania/issues)
