# 快速开始

本指南帮助你构建 Eidolon、渲染第一张图片，并在窗口中预览皮肤。

## 前置条件

- Rust（建议使用最新稳定版）
- 支持 Vulkan、Metal 或 DX12 的 GPU
- 可用的 `wgpu` 后端。无窗口渲染同样需要 adapter；部分平台可使用配置好的 OSMesa 等软件后端。

## 构建

```bash
cargo build
```

## 渲染图片（无窗口）

最小命令使用 classic 手臂、Idle 代表帧和 `800×600` PNG：

```bash
cargo run -- render resources/bingling_sama.png
```

默认输出为 `output.png`。如需 WebP：

```bash
cargo run -- render resources/bingling_sama.png output.webp
```

输出格式由文件扩展名推断。

### 动作预设

可选动作包括 `idle`（默认）、`walk`、`run`、`wave` 和 `fly`：

```bash
cargo run -- render resources/bingling_sama.png --posture wave
cargo run -- render resources/bingling_sama.png --elytra resources/Turtle_Cape.png --posture fly
```

### 渲染动画

添加 `--animate`，并使用 `.gif`、`.webp`、`.apng` 或 `.avif` 输出路径：

```bash
cargo run -- render resources/bingling_sama.png walk.gif --animate --posture walk
```

渲染自定义皮肤和相机角度：

```bash
cargo run -- render \
  resources/bingling_sama.png preview.png \
  --slim \
  --width 1024 \
  --height 1024 \
  --cam-yaw 210 \
  --cam-pitch 90 \
  --cam-zoom 1.2
```

`--cam-zoom` 必须大于 `0`。数值越大画面越大，实现为镜头变焦：相机轨道半径固定，视场角随之变窄。不指定时会自动框住整个角色。

## 窗口预览

```bash
cargo run -- preview resources/bingling_sama.png
```

预览窗口支持与 `render` 相同的场景、相机、姿势和视口参数。鼠标与键盘操作见 [CLI 参考](cli_zh-CN.md#preview)。

## 转换旧版皮肤

旧版单层皮肤（例如 `64x32`）可以转换为正方形双层图集：

```bash
cargo run -- convert resources/SSSSSteven.png converted.png
```

## 识别纹理类型

分析并识别纹理是单/双层皮肤、披风还是鞘翅：

```bash
cargo run -- identify resources/bingling_sama.png
```

## 说明

- 单层皮肤（宽度 = 高度 × 2）在加载时会自动转换为双层。
- 使用 `cargo run -- render --help` 和 `cargo run -- preview --help` 查看完整选项列表。
- 如果渲染器找不到 GPU adapter 或皮肤路径加载失败，请参考 `troubleshooting_zh-CN.md`。
