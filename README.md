# Winc 3D

Winc 3D 是一款面向 Windows、Linux 和 macOS 的本地 3D 模型预览插件。你可以在 Winc 编辑区打开 OBJ、STL 和 GLB 文件，也可以单独运行查看器。两个入口共用 Rust 和 wgpu 渲染器，模型解析和绘制都在本机完成。

## 安装插件

1. 安装 [Winc](https://github.com/DEEIX-AI/Winc/releases) 0.4.0 或更高版本。电脑需要支持 wgpu 的图形适配器和驱动。
2. 在本仓库的 **Actions → Build Winc 3D** 中选择一次成功构建，从 **Artifacts** 下载与系统、处理器匹配的 ZIP。也可以[从源码打包](#构建与打包)。
3. 打开 Winc 的 **设置 → 插件 → 添加插件**，选择 ZIP，启用 Winc 3D 并允许启动包内的预览程序。
4. 在文件树打开模型。可以先试试 [cube.obj](examples/cube.obj)，它会显示为一个包含 12 个三角面的立方体。如果文件已关联其他查看器，右键选择 **打开方式 → Winc 3D**。

### 选择安装包

| 系统 | x64（Intel / AMD） | ARM64（含 Apple 芯片） |
| --- | --- | --- |
| Windows | `winc-3d-0.1.0-windows-x64.zip` | `winc-3d-0.1.0-windows-arm64.zip` |
| Linux | `winc-3d-0.1.0-linux-x64.zip` | `winc-3d-0.1.0-linux-arm64.zip` |
| macOS | `winc-3d-0.1.0-macos-x64.zip` | `winc-3d-0.1.0-macos-arm64.zip` |

Linux 构建使用 Ubuntu 24.04、glibc 和 GTK 3。Windows 如果提示缺少 `VCRUNTIME140.dll`，请安装与程序架构匹配的 Microsoft Visual C++ 运行库。

## 操作

| 操作 | 鼠标或键盘 |
| --- | --- |
| 旋转 | 左键拖动 |
| 平移 | 右键或中键拖动 |
| 缩放 | 滚动滚轮，Winc 画布也支持触控板捏合 |
| 复位 | 左键双击，或聚焦后按 `R` / `Home` |
| 在独立窗口切换模型 | 拖入文件或按 `Ctrl+O`，macOS 可用 `Cmd+O` |

**在编辑区查看**时，每个标签都会保留自己的视角。大画布交互期间会临时降低分辨率，松开鼠标或结束缩放后恢复清晰画面。

要在独立窗口查看，请右键单击文件或标签，选择 **在独立窗口预览 3D 模型**。窗口标题会显示文件名和三角面数。如果新模型加载失败，窗口保留上一个模型，并在标题中显示原因。

也可以解压 ZIP，直接运行 `bin/winc-3d`（Windows 为 `bin/winc-3d.exe`）。省略参数会打开内置立方体，传入一个本地路径即可查看指定文件。

```sh
./bin/winc-3d "我的模型/零件 A.glb"
```

## 模型格式

| 格式 | 可预览的内容 |
| --- | --- |
| OBJ | 多边形三角化、法线、顶点色。忽略外部 MTL 和贴图 |
| STL | ASCII 和二进制三角网格 |
| GLB | 静态场景、节点变换、三角形列表 / 条带 / 扇形、顶点色、基础色和内嵌 PNG / JPEG 基础色贴图 |

查看器只读取选中的本地文件及内嵌数据。远程文件请先下载。导出 GLB 时请嵌入缓冲区和贴图，并关闭 Draco、Meshopt 等压缩扩展。当前版本暂不支持动画、蒙皮、完整 PBR 和精确的透明排序。

## 构建与打包

安装稳定版 [Rust](https://rustup.rs/)，在项目根目录执行以下命令。打包需要 PowerShell 7（`pwsh`）。

| 系统 | 构建依赖 |
| --- | --- |
| Windows | Rust MSVC 工具链、Visual Studio 的「使用 C++ 的桌面开发」组件和 Windows SDK |
| Linux | C/C++ 工具链、pkg-config 和 GTK 3 开发包。Ubuntu 可运行 `sudo apt install build-essential pkg-config libgtk-3-dev` |
| macOS | Xcode Command Line Tools，可运行 `xcode-select --install` |

```sh
cargo run --release --locked -- examples/cube.obj
```

关闭示例窗口后，可构建本机插件包。

```sh
cargo build --release --locked
pwsh -File scripts/package.ps1
```

脚本将插件写入 `dist/winc-3d-<版本>-<系统>-<架构>.zip`。Windows 默认查找当前用户安装的 Winc。各平台都可以通过 `-Winc` 指定 Winc 可执行文件，使用 `winc plugin pack` 校验并打包。未找到 Winc 时，脚本直接生成 ZIP。

[GitHub Actions 工作流](.github/workflows/build.yml) 仅在推送 Git 标签时构建上述六个目标，支持任意标签名。以 `v0.1.0` 为例，在准备发布的提交上创建并推送标签。

```sh
git tag v0.1.0
git push origin refs/tags/v0.1.0
```

在本地复现某个构建任务时，在对应系统上给 `cargo build` 加 `--target <Rust 目标三元组>`，并给打包脚本传入相同的 `-Target`。例如，在搭载 Apple 芯片的 Mac 上运行以下命令。

```sh
cargo build --release --locked --target aarch64-apple-darwin
pwsh -File scripts/package.ps1 -Target aarch64-apple-darwin
```

## 开发与验证

```sh
cargo fmt --check
cargo clippy --locked --release --all-targets -- -D warnings
cargo test --locked --release
```

有图形适配器时，运行 `cargo test --locked --release -- --include-ignored`，额外检查 OBJ、STL 和带贴图 GLB 的离屏渲染像素。

- [模型加载](src/model.rs) 和 [GLB 解析](src/model/glb.rs) 负责读取、变换和归一化网格。
- [相机](src/camera.rs)、[渲染器](src/renderer.rs) 和 [WGSL 着色器](src/renderer/preview.wgsl) 供两种入口共用。
- [独立窗口](src/standalone.rs) 通过 Tao 处理事件，用 wgpu Surface 按需呈现。
- [插件清单](plugin/plugin.json) 注册文件页和菜单。[插件进程](src/winc.rs) 以 `--winc` 启动，通过 [JSON-RPC](src/winc/protocol.rs) 接收画布输入，将 RGBA 像素写入宿主提供的空文件。标准输出专用于协议消息。

提交问题时请附上系统、处理器架构、Winc 版本、使用入口和复现步骤。渲染问题可附上显卡型号和允许公开的最小示例模型。早期技术选型和基准数据见[调研记录](docs/RESEARCH.md)。

## 许可证

Winc 3D 使用 [MIT 许可证](LICENSE)。分发源码或程序时请保留版权和许可声明。安装包中的 `LICENSE-THIRD-PARTY.txt` 列出目标平台的 Rust 依赖、许可标识和各依赖包附带的许可文本。
