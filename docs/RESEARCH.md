# Winc 3D 插件实现路径调研

> 本文归档开源前的原型实验。文中的 0.2.0、0.3.0 是内部测试编号，性能和验收数据仅对应当时的构建。当前版本的安装、平台和开发说明见 [README](../README.md)。

## 0.3.0 原生渲染与验收

原型使用 Rust + wgpu 26.0.1。Winc 0.4.0 通过文件页画布收取像素，独立窗口使用 Tao 0.34.8 和 wgpu Surface。两条路径共用加载器、相机、光照和深度测试。构建和运行均已移除前端和 WebView。下文的 Go、Wry、Three.js 和跨平台试编数据保留为历史记录。宿主协议详见 [Winc 画布集成](#winc-画布集成)。

2026-12-28 本机 Windows x64 验收，Intel Core i5-10400、Intel UHD 630、Rust 1.91.0 MSVC，Release 配置。Winc CLI 校验为 0 错误、0 警告。0.3.0 ZIP 为 2,614,557 字节，0.2.0 ZIP 为 544,745 字节。新包包含清单和 6,317,568 字节的 EXE，解包读取的程序 SHA-256 与 Release 构建一致。独立窗口启动示例和两个 OBJ 路径时，各采样一次的私有提交量为 224.48–224.93 MiB，不含独立显存统计，不能视为实际驻留内存。

通过标准管道模拟 Winc，启动打包程序并加载 12 个三角面的立方体。首个 800 × 600 帧从创建进程前至收到响应用时 319 ms（单次，可能已有驱动缓存）。每档全尺寸请求均包含按下、移动和松开，先预热 5 次，再连续测量 30 次。计时从发送请求前到收到回复，包括渲染、回读、写帧文件和管道往返，不计宿主创建、读取文件及上屏时间。

| 完整帧 | 中位耗时 | P95 |
| --- | ---: | ---: |
| 800 × 600 | 4.73 ms | 5.13 ms |
| 1920 × 1080 | 14.09 ms | 15.23 ms |

以上数据仅说明简单模型在固定尺寸下的协议耗时。调整大小需要重建渲染目标，大模型与高分辨率贴图需另测。不能将该数据换算成 Winc 的实际显示帧率。

- 8 项 Rust 测试通过，包含使用真实图形适配器检查 OBJ、STL、带内嵌贴图 GLB 的前景像素、非对齐行和重复绘制。
- 14 次画布请求覆盖双标签、旋转、平移、缩放、复位、交互降采样、补绘、取消和非对齐宽度。另 5 次请求确认拒绝写入非空文件、拒绝超限尺寸、关闭取消并复用标签后成功绘制。缺失文件能返回错误节点。
- 独立窗口检查了内置示例、指定 OBJ、中文与空格路径、缺失文件的标题反馈及正常退出。实际 Winc 安装后的菜单与交互、独立窗口拖放和选文件对话框、GitHub Actions 及 ARM64 运行尚未人工验证。

## 历史方案 · Go 与 Rust 的 Windows 对照实测

2026-12-28 在同一台 Windows x64 机器上，用两个独立的可见窗口加载同一份 Three.js 页面。对本项目而言，Wry 的主要优势是分发体积和现成的原生子窗口接口。两套方案在本次场景下的动画流畅度接近。若已有 Go 业务代码，单凭当前帧率和实际驻留内存数据，继续使用 MyGo 也合理。

| 指标 | Go + MyGo | Rust + Wry + Tao |
| --- | ---: | ---: |
| 仅宿主 EXE | 5.917 MiB | 0.594 MiB |
| EXE 加相同 HTML 与 Three.js | 6.601 MiB | 1.278 MiB |
| 上述文件逐个 gzip 最高级压缩后合计 | 2.685 MiB | 0.452 MiB |
| 启动至首帧回报 | 913 ms | 841 ms |
| 20 万三角形动画回调频率 | 60.0 FPS | 60.0 FPS |
| 240 万三角形动画回调频率 | 60.0 FPS | 60.0 FPS |
| 两档动画帧间隔 P95 | 16.8 ms | 16.8 ms |
| 静止时整机 CPU 占比 | 0.05% | 0.05% |
| 20 万三角形旋转时整机 CPU 占比 | 0.79% | 0.79% |
| 240 万三角形旋转时整机 CPU 占比 | 0.67% | 0.94% |
| 20 万三角形旋转结束时私有工作集 | 161.69 MiB | 160.15 MiB |
| 静止时私有提交量 | 263.44 MiB | 219.42 MiB |
| 20 万三角形旋转结束时私有提交量 | 265.35 MiB | 222.00 MiB |
| 其中宿主进程私有提交量 | 51.88 MiB | 7.65 MiB |
| 240 万三角形旋转结束时私有提交量 | 269.95 MiB | 228.50 MiB |
| 宿主和 WebView2 进程总数 | 7 | 7 |

**体积。** 加上相同页面后，Rust 版本小 5.32 MiB，约 81%。两个 EXE 分别为 6,204,416 与 623,104 字节，页面与两个压缩排版的 JS 模块合计 717,163 字节。分发估算按文件大小相加，模型、额外加载器、安装器、调试符号、系统 WebView2 Runtime 和系统运行库均另计。Rust 样本动态依赖 MSVC 运行库。正式插件还需加上文件读取、资源协议和 Winc 适配代码。

**内存。** 私有工作集表示当前独占的驻留物理内存，按 Windows 的 WorkingSetPrivate 统计。私有提交量表示进程申请、系统承诺提供的私有内存，按 PrivateMemorySize64 统计。普通场景下两者的中位数差距分别为 1.54 MiB 和 43.35 MiB。私有工作集的样本区间重叠，共享页和 GPU 显存另计。

**性能。** 每个方案先预热一次，之后交替启动各三次，表中给出各指标中位数。启动计时从创建进程前到本机服务收到页面首帧回报，包含页面加载、网格生成、首次渲染、同步读回一个像素和一次动画回调。启动样本区间重叠。重载时 CPU 采样波动也较大。动画统计基于 requestAnimationFrame，相同的 60 Hz 回调频率只能说明本次页面调度表现接近，GPU 实际呈现帧率与最大吞吐量尚待独立测量。

### 正式轮次原始数据

| 方案与轮次 | 首帧 ms | 普通私有工作集 MiB | 普通私有提交 MiB | 普通 CPU | 重载 CPU |
| --- | ---: | ---: | ---: | ---: | ---: |
| Rust 1 | 921 | 160.00 | 222.00 | 0.79% | 1.62% |
| Go 1 | 833 | 161.02 | 264.32 | 0.87% | 0.67% |
| Go 2 | 925 | 161.69 | 265.76 | 0.65% | 0.67% |
| Rust 2 | 841 | 162.76 | 224.09 | 0.84% | 0.72% |
| Rust 3 | 813 | 160.15 | 221.36 | 0.69% | 0.94% |
| Go 3 | 913 | 161.88 | 265.35 | 0.79% | 0.79% |

### 复测条件

- Windows 26H2（Build 26300），Intel Core i5-10400，12 个逻辑处理器，Intel UHD 630，ANGLE Direct3D 11，WebView2 149。两端均启用抗锯齿，画布 960 × 640，像素比 1。
- Go 1.27.5、MyGo v1.0.0-beta.17。设置 `mygo_noinspector,mygo_nodownload`、`-trimpath`、`-s -w -X github.com/egoist/mygo.production=1 -H=windowsgui`。Rust 1.91.0 MSVC、Wry 0.53.5、Tao 0.34.5、webview2-com 0.38.2。使用 Cargo release、thin LTO、单个 codegen unit、strip 和 panic abort。
- 每次新建进程，各方案复用自己的 WebView2 配置目录。共用的本机 HTTP 服务以 no-store 返回 Three.js 0.178.0 和页面。静止时停止绘制，首帧后等待 2.4 秒再测 2.6 秒静止 CPU。普通场景为 TorusKnotGeometry(0.78, 0.28, 1000, 100) 配 MeshNormalMaterial，重载场景用 InstancedMesh 复用同一网格绘制 12 份。每档旋转 5.2 秒，帧统计跳过开头约 1 秒。
- CPU 用宿主及其 WebView2 后代进程累计 CPU 时间增量除以墙钟时间和 12 个逻辑处理器。资源统计排除测试服务和采集程序。独立窗口测试覆盖相同前端和渲染引擎，Winc 内嵌、多标签、大纹理文件、模型解码、IPC 传输和长时间峰值占用需另测。
- 源码复核可查 [MyGo 窗口参数](https://github.com/egoist/mygo/blob/v1.0.0-beta.17/window.go#L233)、[MyGo 构建开关](https://github.com/egoist/mygo/blob/v1.0.0-beta.17/cmd/mygo/build.go#L289) 和 [Wry 窗口创建接口](https://docs.rs/wry/0.53.5/wry/struct.WebViewBuilder.html#method.build_as_child)。

## 历史方案 · 从 Windows x64 交叉编译

以同版 MyGo 和 Wry + Tao 的最小 WebView 独立程序为样本，加载 `about:blank`。编译后读取 PE、ELF 和 Mach-O 文件头核对架构。跨平台运行、Three.js 的 WebGL2 支持、Winc 宿主集成和签名安装包均需在目标环境另行验证。

| 目标 | Go + MyGo | Rust + Wry |
| --- | --- | --- |
| Windows x64 | 前次本机构建和运行通过 | 前次本机构建和运行通过 |
| Windows x86 | 通过，PE i386 | 通过，PE i386。已安装 MSVC x86 和 Windows SDK，另加 Rust i686 标准库 |
| Windows ARM64 | 通过，PE ARM64 | Wry 库编译通过，应用链接失败。已有 ARM64 SDK，缺少 ARM64 MSVC 运行库 |
| Linux x64、ARM64 | 两个 ELF 均通过 | 本轮未试编。需要对应架构的链接器、GTK 3 和 WebKitGTK 4.1 等开发库，建议用 Linux 构建机 |
| macOS Intel、Apple Silicon | 两个 Mach-O 均通过 | 本轮未试编。需要 Apple SDK、链接器及 WebKit 等框架，建议用 macOS 构建机 |

**Go。** 本次使用 Go 1.27.5，设置 `CGO_ENABLED=0`，逐个指定 `GOOS` 和 `GOARCH` 运行 `go build`。MyGo CLI 也支持 `mygo build -platform windows/amd64,windows/arm64,linux/amd64,linux/arm64,darwin/universal`。若以后引入需要 cgo 的原生模型库，还需准备目标工具链。Linux 上此版本 MyGo 的网页窗口需要 GTK 4.14+ 和 WebKitGTK 6.0。[MyGo 发布说明](https://github.com/egoist/mygo/blob/v1.0.0-beta.17/docs/distribution.md) · [运行依赖](https://github.com/egoist/mygo/blob/v1.0.0-beta.17/docs/getting-started.md)

**Rust。** 在 Windows MSVC 上先配置目标架构的 Visual Studio C++ Build Tools 和 Windows SDK，再用 `rustup target add aarch64-pc-windows-msvc` 和 `cargo build --release --target aarch64-pc-windows-msvc` 构建 ARM64 发布版。本轮用 Cargo 默认开发配置验证链接。缺少 ARM64 工具时，本机 PATH 误选 BusyBox 的 `link.exe`，显式切换到 `rust-lld` 并指定 Windows SDK 的 ARM64 库目录后，链接器报告缺少 `msvcrt.lib`。[Wry 平台依赖](https://docs.rs/wry/0.53.5/wry/#platform-considerations) · [Rust 交叉编译](https://rust-lang.github.io/rustup/cross-compilation.html)

**发布。** 两种方案都可复用静态 Three.js 资源。Windows 安装器另需打包工具，macOS 常规签名、公证及 DMG 制作建议在 Mac 完成。跨平台发行还需确认目标 Winc 有相应架构版本及视图接口，Windows HWND 方案仅适用于 Windows。

## 历史方案 · Rust 方案与选型

若 Winc 允许插件在 UI 线程管理专用原生子窗口，建议先验证 **Rust + Wry + Three.js**。Wry 负责 WebView2，Three.js 继续承担加载、材质、相机和交互。若 Winc 直接提供能运行 WebGL2 的页面容器，优先在该容器加载相同的查看器页面，按宿主支持的方式提供模型资源。

| 路线 | 适用条件 | 实现成本与限制 |
| --- | --- | --- |
| Go + [egoist/mygo](https://github.com/egoist/mygo) + Three.js | 保留原定 Go 技术栈 | 已验证 Windows 独立窗口使用 WebView2。WindowOptions.Parent 接收 MyGo 的 *Window，NativeHandle() 可读取自身 HWND。外部 HWND 的直接挂载接口待确认 |
| Rust + Wry + Three.js | 能取得有效的父窗口和 UI 线程回调 | 已核对 Wry 的子窗口和协议接口。需要 WebView2 正常启动并提供 WebGL2 |
| Rust + Tauri + Three.js | Winc 启动独立查看器，需要应用窗口、命令和打包能力 | 本机 Tauri 2.9.2 的 `Window::add_child` 需要桌面端 `unstable` 特性，接收 Tauri 自己的窗口。仍需另行解决 Winc 标签页接入 |
| Rust + wgpu | 宿主提供适合创建渲染表面的窗口，或提供离屏图像更新与输入通道 | 可走原生 GPU 管线。需要实现网格上传、着色器、深度缓冲、材质、相机交互和设备恢复。缓存里缺少 wgpu，本轮仅完成 DX12 能力探测 |

### Wry 接入细节

1. 在宿主提供的 UI 回调里取得专用父窗口和客户区尺寸，确认线程兼容 COM STA 且持续处理 Windows 消息。通过 `raw-window-handle` 的 `HasWindowHandle` 传入父窗口，用 `WebViewBuilder::build_as_child` 创建视图。测试程序使用 Tao 创建父窗口。正式嵌入时由宿主驱动消息循环，父窗口需存活到视图销毁之后。
2. 为每个标签保存一个 `WebView`。布局或 DPI 变化时用物理像素调用 `set_bounds`，切换标签时调用 `set_visible`，处理 `focus` 和 `focus_parent`。关闭时先取消对应请求并在 UI 线程释放视图。Wry 的 Windows 后端在析构时关闭控制器并销毁子窗口。
3. 用 `with_asynchronous_custom_protocol` 提供同源页面、Three.js 模块和模型字节。以 `model://localhost/index.html` 为例，Wry 在 Windows 默认映射为 `http://model.localhost/index.html`。页面通过相对 URL 读取模型，Rust 按请求标识解析已选文件及关联资源。用 `with_ipc_handler` 收取就绪、加载结果和错误，避免通过 JSON 复制整份模型。
4. 最小验收先在标签中绘制已知颜色并回读像素，再加载立方体、改变相机位置并比较两帧。若创建 WebView2 失败，单独记录创建阶段、运行时版本和浏览器日志，区分初始化失败与页面加载失败。

### 原生渲染备选

如果目标机器上的 WebView2 启动或 WebGL2 兼容性持续影响预览，可用相同窗口验证 wgpu。先建立 `Surface`，选择兼容的适配器，申请设备和队列，绘制带深度缓冲的三角形。窗口宽高为零时暂停绘制，恢复时重配表面。首个模型使用 `tobj` 读取已有立方体，再评估 `gltf` 和 `stl_io`。若走离屏路径，还需测量 GPU 读回、画面传输和输入往返耗时。

## 早期隐藏子窗口测试

使用 Rust 1.91.0、MSVC x64、Tao 0.34.5、Wry 0.53.5 和 raw-window-handle 0.6.2。早期测试通过 rustc 链接本机已有的依赖构建产物，父窗口由 Tao 在同一进程创建。后续独立 Cargo 构建和可见窗口渲染均已通过，Winc 联调仍待验证。

| 检查项 | 结果 |
| --- | --- |
| 原生子窗口 | 连续两轮用 `GetParent` 核对父窗口，客户区从 320 × 240 调整到 640 × 360。Tao 在释放时投递销毁消息，分发消息后两次 `IsWindow` 均返回 0 |
| Wry 接口 | 子窗口创建、尺寸、显隐、焦点、脚本调用、IPC 和异步协议通过类型检查。包含 WebView2 和本地资源处理的测试程序编译、链接成功 |
| Wry 运行 | 默认配置下等待 `build_as_child` 超时。禁用 GPU 重试时日志显示 GPU 进程反复以 `0xC0000022` 退出，进程内 SwiftShader 重试也超时。尚未收到页面请求或 IPC 回执，实际绘制待验证 |
| Direct3D 12 | 以功能级别 11_0 和空输出指针调用 `D3D12CreateDevice`，返回 `S_FALSE (0x00000001)`，表示默认适配器通过能力检测。设备创建、wgpu 表面呈现和模型绘制仍待验证 |

## Winc 画布集成

2026-12-28 核实 GitHub 最新正式版和本机均为 Winc 0.4.0。插件从 0.2.0 起使用代码插件的文件页和全页画布，独立预览通过右键菜单启动。安装与操作见 [README.md](../README.md)。[Winc 0.4.0 发布说明](https://github.com/DEEIX-AI/Winc/releases/tag/v0.4.0)

1. `type: code` 和 `main.command` 注册常驻进程。通过 `contributes.pages[].opens` 关联模型，接收 `winc/pageOpened` 中的 `page`、`tab` 和本地路径。标准输入输出采用带 Content-Length 的 JSON-RPC 2.0。[官方清单](https://winc.si/schema/plugin.schema.json) · [代码插件样例](https://github.com/DEEIX-AI/Winc/blob/v0.4.0/crates/winc-app/src/app/plugins/scaffold/code.rs)
2. Winc 的页面节点列表没有直接嵌入 HTML 或 HWND 的节点。通过 `winc/render` 发出唯一的顶层 `canvas` 节点，声明 `version: 1`、`formats: ["rgbaFile"]`，省略高度以填满编辑区。[节点列表](https://github.com/DEEIX-AI/Winc/blob/v0.4.0/crates/winc-app/src/app/plugins/code/messages.rs#L74) · [画布实现](https://github.com/DEEIX-AI/Winc/blob/v0.4.0/crates/winc-app/src/app/plugins/code/views/canvas.rs#L362)
3. 宿主发出 `winc/canvasFrame` 请求，携带像素尺寸、缩放比例、输入队列和帧文件。0.3.0 使用 wgpu 离屏绘制，在 GPU 回读时按 256 字节对齐行跨度，逐行去除填充后按从上到下的顺序写入已有的空文件，原样返回请求 ID 和文件 token，同时报告实际宽高及字节数。源代码规定每边最多 8192 像素，文件帧最多 64 MiB，内联帧最多 760 KiB。[帧格式](https://github.com/DEEIX-AI/Winc/blob/v0.4.0/crates/winc-app/src/app/plugins/code/views/wire.rs#L364) · [输入事件](https://github.com/DEEIX-AI/Winc/blob/v0.4.0/crates/winc-app/src/app/plugins/code/views/canvas/input.rs#L47)
4. Winc 合并连续输入，切换标签时可用 `$/cancelRequest` 取消在途帧。插件按请求 ID 取消，按请求对象区分迟到结果，收到 `winc/pageClosed` 后移除标签状态并在相关任务结束后释放模型资源。交互中的缩小帧由 Winc 缩放显示，滚轮或捏合后用 `winc/redrawCanvas` 补绘。[缩放绘制](https://github.com/DEEIX-AI/Winc/blob/v0.4.0/crates/winc-app/src/view/plugin_page/canvas.rs)

早期 MyGo 与 Wry 的对照数据仅覆盖独立窗口。正式工程的文件解析、资源嵌入和交互已发生变化，实际包体和性能应以当前构建为准。

## 复核入口

- [Wry 0.53.5 子窗口与资源协议](https://docs.rs/wry/0.53.5/wry/struct.WebViewBuilder.html) · [Windows 后端源码](https://docs.rs/crate/wry/0.53.5/source/src/webview2/mod.rs) · [多视图示例](https://docs.rs/crate/wry/0.53.5/source/examples/multiwebview.rs)
- [Tauri 2.9.2 窗口接口](https://docs.rs/tauri/2.9.2/tauri/window/struct.Window.html) · [wgpu 渲染表面](https://docs.rs/wgpu/latest/wgpu/struct.Surface.html) · [D3D12CreateDevice 返回值](https://learn.microsoft.com/windows/win32/api/d3d12/nf-d3d12-d3d12createdevice)
- 宿主接口可从样例引用的 [Winc 插件清单规范](https://winc.si/schema/plugin.schema.json) 和 [Winc 插件注册仓库](https://github.com/DEEIX-AI/winc-registry) 继续核对。
- [WebView2 线程模型](https://learn.microsoft.com/microsoft-edge/webview2/concepts/threading-model) · [本地资源加载方式](https://learn.microsoft.com/microsoft-edge/webview2/concepts/working-with-local-content)
- [Three.js WebGLRenderer](https://threejs.org/docs/#api/en/renderers/WebGLRenderer) · [OBJLoader](https://threejs.org/docs/#examples/en/loaders/OBJLoader) · [GLTFLoader](https://threejs.org/docs/#examples/en/loaders/GLTFLoader) · [OrbitControls](https://threejs.org/docs/#examples/en/controls/OrbitControls)
