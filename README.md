# Winc 3D

在 Winc 标签页中预览本地和 SSH 远程工作区的 **OBJ、STL、GLB** 模型。支持 Windows、Linux 和 macOS 的 x64 与 ARM64 设备。

## 安装

1. 安装 [Winc](https://github.com/DEEIX-AI/Winc/releases) 0.4.0 或更高版本。
2. 从 [GitHub Releases](https://github.com/Rehtt/winc-3d/releases/latest) 下载与系统和处理器匹配的 ZIP。Apple 芯片的 Mac 选 `macos-arm64`，Intel Mac 选 `macos-x64`。
3. 在 Winc 的 **设置 → 插件 → 添加插件** 中选择 ZIP，启用 Winc 3D 并允许启动预览程序。

从 0.1.0 升级时，请先卸载旧版再安装。新版插件 ID 为 `rehtt.winc-3d`。

需要支持 wgpu 的显卡和驱动。Windows 版静态链接 Visual C++ 运行库。Linux 需要 GTK 3，发布包使用 Ubuntu 22.04 构建。

## 使用

在文件树中直接打开模型。预览 SSH 文件时，Winc 通过当前连接将所选模型读入本地临时快照，插件在本机渲染。Winc 0.4.0 的单个快照上限为 256 MiB。

本地模型也可以右键选择 **在独立窗口预览 3D 模型**。可以先试试 [示例立方体](examples/cube.obj)。

| 操作 | 快捷方式 |
| --- | --- |
| 旋转 | 左键拖动 |
| 平移 | 右键或中键拖动 |
| 缩放 | 滚轮，Winc 画布也支持触控板捏合 |
| 复位 | 左键双击、`R` 或 `Home` |
| 独立窗口切换模型 | 拖入文件或按 `Ctrl+O`，macOS 用 `Cmd+O` |

支持 ASCII 和二进制 STL。OBJ 忽略外部材质和贴图。GLB 支持静态模型和内嵌 PNG、JPEG 贴图，导出时请嵌入资源并关闭 Draco、Meshopt 压缩。

[MIT 许可证](LICENSE)
