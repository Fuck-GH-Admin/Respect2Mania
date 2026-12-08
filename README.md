# Respect2Mania

浏览本机 DJMAX RESPECT V 的音符、Gear、判定和 Coolbomb，将选好的组合导出为 osu!mania 的 OSK 皮肤。支持 4K、5K、6K 和 8K。

## 下载与运行

在 [GitHub Releases](https://github.com/Fuck-GH-Admin/Respect2Mania/releases) 下载适合你的版本。

- **Windows x64** 双击 Respect2Mania-windows-x86_64.exe。应用以当前用户身份运行。
- **Linux x86_64** 给 Respect2Mania-linux-x86_64.AppImage 添加执行权限后运行。没有 FUSE 时，可在终端追加参数 --appimage-extract-and-run。

程序通过 Steam 的 libraryfolders.vdf 与 appmanifest_960170.acf 定位游戏。Windows 从 Steam 注册表项找客户端，Linux 检查常见原生、Flatpak 和 Snap 位置，也支持额外磁盘上的 Steam 库。可直接选择游戏目录、aa 目录或 Steam 安装目录。

## 选择和导出

1. 左侧搜索并挑选音符、Gear、判定和 Coolbomb。
2. 左侧、右侧和底部饰件默认跟随 Gear 一起切换。在右侧开启「取消绑定饰件」可分别选择。中间可以切换预览键数。
3. 勾选要导出的键数，给皮肤命名并导出 OSK。osu! 会按目标客户端的判定规则游玩。

底部动画按原始宽高比预览和导出。使用默认按键图的键数会等比缩小底部饰件，给默认按键留出空间。左右插槽在客户端显示静态图，转换得到的侧边动画帧保存在 OSK 内的 respect2mania/left 和 respect2mania/right。Unity 的 2D 定位、变换和透明度曲线用于烘焙饰件。材质、粒子、运行时效果和特定游玩事件的触发由目标客户端决定。 [osu!mania 皮肤格式](https://osu.ppy.sh/wiki/en/Skinning/osu%21mania#stage)

## 从源码运行和验证

需要 Python 3.13 或 uv。Linux 运行 bash launch.sh，Windows 双击 launch.cmd。启动脚本会为项目安装依赖。

```bash
python -m pip install -r requirements.txt
python -m unittest discover -s tests -v
python -m scripts.verify_installed_skins --report test-results/installed-skins.jsonl
```

本机全量验证会重新打包每个可导出皮肤，检查 4K、5K、6K 和 8K 的引用、PNG 与 ZIP，并读取目录中的其他皮肤素材。JSONL 报告保存在给定位置。需要指定安装位置时可加 --game。测试用皮肤和游戏资产从本机读取。

## 构建

[GitHub Actions 工作流](.github/workflows/release.yml) 在各自的平台上构建及验证单文件发行包。Windows 步骤会检查 PE 清单中的 asInvoker 和 uiAccess=false。v 开头的版本标签会在两个平台均通过后生成发布草稿。用打包后的程序读过实际安装并核对下载文件后，再发布草稿。

本地复现构建可安装 packaging/requirements.txt，然后运行工作流中的同平台命令。发行包内含 [第三方声明](packaging/THIRD_PARTY.md) 和依赖提供的许可证。
