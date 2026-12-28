# winc-3d

这是 Winc 的本地 3D 预览插件。使用 Rust、wgpu 和 WGSL，开发说明和协作沟通默认使用中文。

## 工程约定

- `plugin/plugin.json` 通过 `contributes.pages[].opens` 关联本地模型，使用 `--winc` 启动代码插件。独立预览菜单使用 `shell: false` 并将路径作为单个参数传递。程序路径、权限和打包脚本保持一致。
- `src/winc.rs` 按标签管理模型、相机和在途请求，后台读取与 GPU 渲染分开。关闭、重开和取消后丢弃过期结果。`src/winc/protocol.rs` 负责协议和画布输入。标准输出专供 JSON-RPC，只向宿主提供的已有空文件写入当前帧。
- `src/standalone.rs` 通过 Tao 驱动独立窗口和按需重绘。窗口操作在 UI 线程执行，文件解析放在后台。两种入口共用 `src/camera.rs` 与 `src/renderer.rs`。
- `src/model.rs` 和 `src/model/glb.rs` 只读取选定文件和内嵌资源。模型归一化后上传 GPU。修改顶点数据时同步检查 WGSL 输入布局。
- 提交 `Cargo.lock`。构建目录、安装包和复制到 `plugin/bin/` 的程序由构建生成。Cargo 与插件清单的版本号保持一致。

## 验证

1. 执行 `cargo fmt --check`、`cargo clippy --locked --release --all-targets -- -D warnings`、`cargo test --locked --release`、`cargo build --release --locked`。有 GPU 的机器上给测试命令追加 `-- --include-ignored`，检查真实离屏渲染。
2. 用 `cargo run --release --locked -- examples/cube.obj` 验证独立预览。检查旋转、平移、缩放、复位、调整窗口、模型切换、关闭重开、中文空格路径和无效路径。
3. Windows 下运行 `pwsh -File scripts/package.ps1`。涉及插件入口时用本机 Winc 校验清单，验证文件页、切换标签、取消、关闭、调整大小和独立预览菜单。协议模拟与实际宿主安装验收分开记录。
