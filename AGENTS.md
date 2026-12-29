# winc-3d

这是 Winc 的本地 3D 预览插件。使用 Rust、wgpu 和 WGSL，开发说明和协作沟通默认使用中文。

## 工程约定

- `plugins/winc-3d/plugin.json` 使用社区 ID `rehtt.winc-3d`，通过 `contributes.pages[].opens` 关联本地模型，使用 `--winc` 启动代码插件。独立预览菜单使用 `shell: false` 并将路径作为单个参数传递。程序路径、权限和打包脚本保持一致。
- `src/winc.rs` 按标签管理模型、相机和在途请求，后台读取与 GPU 渲染分开。关闭、重开和取消后丢弃过期结果。`src/winc/protocol.rs` 负责协议和画布输入。标准输出专供 JSON-RPC，只向宿主提供的已有空文件写入当前帧。
- `src/standalone.rs` 通过 Tao 驱动独立窗口和按需重绘。窗口操作在 UI 线程执行，文件解析放在后台。两种入口共用 `src/camera.rs` 与 `src/renderer.rs`。
- `src/model.rs` 和 `src/model/glb.rs` 只读取选定文件和内嵌资源。模型归一化后上传 GPU。修改顶点数据时同步检查 WGSL 输入布局。
- 提交 `Cargo.lock`，同步维护根目录与插件目录的许可证。市场将 ZIP 解压到 `plugins/winc-3d/.winc-bin/`，程序位于其 `bin/` 下。`scripts/package.ps1` 在 `target/` 生成独立的手动安装清单，直接使用包内 `bin/`。生成的程序和 ZIP 由 Git 忽略。

## 验证

1. 执行 `cargo fmt --check`、`cargo clippy --locked --release --all-targets -- -D warnings`、`cargo test --locked --release`、`cargo build --release --locked`。有 GPU 的机器上给测试命令追加 `-- --include-ignored`，检查真实离屏渲染。
2. 用 `cargo run --release --locked -- examples/cube.obj` 验证独立预览。检查旋转、平移、缩放、复位、调整窗口、模型切换、关闭重开、中文空格路径和无效路径。
3. Windows 下运行 `pwsh -File scripts/package.ps1`。涉及插件入口时用本机 Winc 校验清单，验证文件页、切换标签、取消、关闭、调整大小和独立预览菜单。协议模拟与实际宿主安装验收分开记录。
4. 使用 PowerShell 7 和 `winc-wp@0.1.5`，在仓库根目录运行 `wp check plugins/winc-3d` 和 `wp test plugins/winc-3d`。`wp.toml` 通过 `-WpBuild` 调用根目录的 Rust 工程。升级 wp 时核对登记分支名和 JSON 输出字段。

## 发布规则

- 发布前完成上述验证，确认 `Cargo.toml`、`Cargo.lock` 和 `plugins/winc-3d/plugin.json` 中的项目版本一致。升版时移除上一版的 `main.binaries`。先将版本提交推送到默认分支，再在该提交上创建 `v<版本号>` 附注标签（`git tag -a`）。等待清单写回后再推进默认分支。
- **创建标签时必须填写附注，说明这个版本具体变动了什么。** 用中文写明相对上一版的新增功能、修复和兼容性变化，按实际内容取舍。首版写明主要功能。仅写版本号或“更新版本”无法说明变动。
- 附注全文将用作 GitHub Release 正文。面向用户撰写，可用 Markdown 分段或列出变更。多行说明可用 `git tag -a v0.1.0 --cleanup=whitespace -F notes.md` 从 UTF-8 文件读取并保留 Markdown 标题。

以首次发布为例，按实际版本和变更替换命令中的内容。

```sh
git tag -a v0.1.0 -m "首次发布，支持在 Winc 标签页和独立窗口中预览 OBJ、STL 和 GLB 模型。" -m "提供 Windows、Linux 和 macOS 的 x64 与 ARM64 安装包。"
git tag --list --format='%(contents)' v0.1.0
git push origin refs/tags/v0.1.0
```

推送标签会触发 [发布工作流](.github/workflows/build.yml)。轻量标签、空附注和版本不符的标签会在构建前被拒绝。六个目标全部构建成功后，工作流自动发布 GitHub Release 并附上六个 ZIP。发布后核对正文和安装包。

## Winc Registry

- 默认分支须允许本仓库 `GITHUB_TOKEN` 推送清单提交。`manifest` 作业从已发布的 ZIP 计算大小和 SHA-256，更新 `main.binaries`。这一提交是 Registry 固定的源码版本。
- 在 Actions Secrets 配置 `WINC_REGISTRY_TOKEN`，使用能创建和写入个人 Fork、向公开仓库提交及编辑 PR 的 GitHub 用户令牌（例如带 `public_repo` 的经典 PAT）。首次登记时 `--yes` 会将该账号列为作者。
- `registry` 作业使用 `wp publish plugins/winc-3d --yes --json` 执行校验、测试和登记，自动在 [官方索引](https://github.com/DEEIX-AI/winc-registry) 创建收录或更新 PR。CI 将对应版本的 Release 正文原样写入 PR 的 `## Changes`，附上构建与发布链接。重跑作业会同步更新该段，人工审核说明请写在自动生成的区段外。查看 Actions 摘要中的 PR，跟进维护者审核。
- 令牌缺失或登记失败时，在原工作流重跑失败的作业。已有 PR 会复用。可在本地从已推送的默认分支运行 `wp publish plugins/winc-3d --dry-run` 预览登记，或用 `--status` 查看审核进度。
