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

## 发布规则

- 发布前完成上述验证，确认 `Cargo.toml`、`Cargo.lock` 和 `plugin/plugin.json` 中的项目版本一致。在对应提交上创建附注标签（`git tag -a`），建议命名为 `v<版本号>`。
- **创建标签时必须填写附注，说明这个版本具体变动了什么。** 用中文写明相对上一版的新增功能、修复和兼容性变化，按实际内容取舍。首版写明主要功能。仅写版本号或“更新版本”无法说明变动。
- 附注全文将用作 GitHub Release 正文。面向用户撰写，可用 Markdown 分段或列出变更。多行说明可用 `git tag -a v0.1.0 --cleanup=whitespace -F notes.md` 从 UTF-8 文件读取并保留 Markdown 标题。

以首次发布为例，按实际版本和变更替换命令中的内容。

```sh
git tag -a v0.1.0 -m "首次发布，支持在 Winc 标签页和独立窗口中预览 OBJ、STL 和 GLB 模型。" -m "提供 Windows、Linux 和 macOS 的 x64 与 ARM64 安装包。"
git tag --list --format='%(contents)' v0.1.0
git push origin refs/tags/v0.1.0
```

推送标签会触发 [发布工作流](.github/workflows/build.yml)。轻量标签和空附注会在构建前被拒绝。六个目标全部构建成功后，工作流自动发布 GitHub Release 并附上六个 ZIP。发布后核对正文和安装包。
