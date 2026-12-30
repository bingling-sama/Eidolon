# Preset Views (issue #46) — 调研与方案

父 issue：#20。子 issue：#45（camera pan）、#46（预设视角）、#47（背景/全景）。

## 现状调研结论（2026-12-17）

1. **无快照测试基建**：`crates/` 全仓无 `insta`、无 `.snap` 文件、无图片对比测试。
   renderer 现有测试只测 buffer 布局/像素搬运（`renderer/readback.rs`），不跑 GPU 渲染。
2. **CI 已有 headless wgpu 环境**：`.github/workflows/ci.yml` 的 `rust-test` job 安装
   mesa llvmpipe 软渲染驱动，用 `LIBGL_ALWAYS_SOFTWARE=1` +
   `MESA_LOADER_DRIVER_OVERRIDE=llvmpipe` 跑 `cargo test --workspace --tests -- --test-threads=1`。
   因此真实 GPU（软渲染）图片快照测试在 CI 可跑，无需额外 GPU runner。
3. **yaw/pitch 语义**：`Camera::get_view_matrix` 用 `(pitch - 90°)` 作极角，
   `ORBIT_RADIUS = 4.0`。preset 的 yaw/pitch 值须在此语义下验证方向。
4. **CLI 构造点**：`crates/cli/src/scene.rs:413-418` 用 `scene.cam_yaw/cam_pitch` 构造
   `Camera`。`--view` 需在此处做「显式 --cam-yaw/--cam-pitch 覆盖 preset 值」的处理。
5. **WASM**：`CanvasRenderer::set_camera(yaw,pitch,scale)` 已存在，`setViewPreset` 为新增。

## 参考模式

- `AnimationPreset`（`core/src/animation.rs`）：`#[derive(Clone, Copy, Debug, PartialEq, Eq)]`
  的枚举，是「有限、封闭、可命名集合」的最佳参照。CLI 用 clap `ValueEnum` parse。
- `Posture` + `DefaultPostures`（`core/src/character.rs`）：struct + 常量集合，用于字段多且
  可自由组合的场景。视角只有 yaw/pitch 两个关联值，用枚举更合适。

## 方案定案

| 决策点 | 结论 |
|---|---|
| 枚举位置 | `core/src/camera.rs`，`pub enum ViewPreset`，`Camera::set_view_preset(&mut self, ViewPreset)` |
| 视角值 | Front(180,90) Back(0,90) Left(270,90) Right(90,90) Top(180,180) Isometric(225,60) |
| target | `set_view_preset` 不动 target，只设 yaw/pitch（正交于 #45） |
| 快照测试 | 引入 insta 图片快照（真实软渲染） |
| CLI 关系 | `--view` 与 `--cam-yaw/--cam-pitch` 不互斥；显式给的 yaw/pitch 优先覆盖 preset |
| 错误处理 | core 强类型枚举无运行时错误；WASM `setViewPreset(&str)` 用 `Result<_, JsValue>`；CLI 用 `ValueEnum` |

## 待解决 / 风险

- **跨平台快照稳定性**：llvmpipe 软渲染与真实 GPU 光栅化/浮点可能有细微像素差异，
  快照基准图需在 CI 软渲染环境下生成，避免本地 GPU 生成的基准图在 CI 上对不上。
