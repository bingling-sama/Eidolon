# 开发指南

本指南记录修改 Eidolon 时常用的本地命令。

## 环境准备

安装最新稳定版 Rust toolchain，然后在仓库根目录构建：

```bash
cargo build
```

渲染器会从 `resources/` 加载模型和示例纹理，因此建议从仓库根目录执行命令，除非传入绝对路径。

代码格式化由 [dprint](https://dprint.dev) 统一管理（配置见仓库根目录 `dprint.json`）。
`pnpm install` 会安装 dprint 可执行文件，格式化或校验：

```bash
pnpm format
pnpm format:check
```

## 常用命令

```bash
dprint check
cargo clippy --workspace --all-targets --all-features
cargo test -p eidolon-core --lib -- --test-threads=1
cargo test -p eidolon-cli
cargo test -p eidolon-server
cargo run -- render resources/bingling_sama.png
cargo run -- preview resources/bingling_sama.png
cargo bench -p eidolon-core
pnpm --dir examples/wasm run test:e2e
```

`cargo bench` 执行内存渲染、资源处理以及基于临时目录的动画导出基准测试。

## 测试说明

- **核心库单元测试** (`crates/core`)：覆盖投影矩阵、相机预设、皮肤图集转换、纹理分析与格式分类、动画预设与共用动画时钟、nametag 光栅化、模型加载与多格式输出编码。使用 `cargo test -p eidolon-core --lib -- --test-threads=1` 运行。
- **CLI 参数测试** (`crates/cli`)：覆盖场景相机覆盖顺序、命令行参数解析、默认值及子命令选项。使用 `cargo test -p eidolon-cli` 运行。
- **服务端微服务测试** (`examples/server`)：包含单元测试与 HTTP 集成测试，覆盖查询参数解析、分辨率缩放、多源参数合并、URL 百分号编码、日期格式化、不透明背景混合、默认皮肤回退、双视角拼接、多角色场景渲染与 HTTP 路由分发。使用 `cargo test -p eidolon-server` 运行。
- **WASM 浏览器端 E2E 测试** (`examples/wasm`)：通过 Playwright 验证相机预设、自定义视角、真实浏览器中 WebGPU 画布呈现、动画循环、响应式控件与多格式导出。使用 `pnpm --dir examples/wasm run test:e2e` 运行。

用 `cargo test -p eidolon-core --test camera_presets` 检查六个视角。跨显卡比较允许少量边缘和颜色差异，
另有保留透明度的黑图、白图及水平镜像反例。CI 的 Camera snapshots 作业固定使用 Lavapipe，
设置 `EIDOLON_EXACT_PRESETS=1` 和 `INSTA_UPDATE=no`，由 insta 逐字节校验 PNG。
渲染结果有意变化时，请下载并检查 `camera-presets` 产物，将确认过的图片手动替换到
`crates/core/tests/snapshots/camera_presets/` 再提交。CI 不会自动接受变化。

用 `cargo bench -p eidolon-core --bench performance_benchmark -- camera_projection` 比较透视和正交投影矩阵的计算开销。

可以使用命令行进行手动 smoke test：

```bash
cargo run -- render resources/bingling_sama.png
cargo run -- render resources/bingling_sama.png out.webp --slim --posture wave
cargo run -- identify resources/bingling_sama.png
```

修改渲染行为时，建议对比修改前后的输出图片。`resources/` 中的示例资源覆盖 classic、slim 几何，以及单层皮肤转换。

## 添加资源

皮肤文件：

- 使用 PNG。
- 使用正方形双层皮肤，例如 `64x64`；或旧版单层皮肤，即 `width == height * 2`，例如 `64x32`。
- 纤细手臂（Alex 风格，3px）添加 `--slim` 参数，经典手臂（Steve 风格，4px）省略即可。

OBJ 模型：

- 保留 `architecture_zh-CN.md` 中列出的必需对象名。
- 保持 UV 与 Minecraft 皮肤图集坐标对齐。
- 确认内层和外层 mesh 都能正确渲染。
