# 架构说明

Eidolon 由一个命令行程序和一个可复用渲染库组成。命令行负责解析场景参数并调用库完成单帧
渲染。库负责 GPU 初始化、皮肤加载、模型加载、单帧渲染与输出策略。

## Workspace 结构

Eidolon 采用 Cargo + pnpm Monorepo 架构：

- `crates/core` (`eidolon-core`)：纯渲染引擎核心库。
  - `src/lib.rs` 暴露核心模块：`animation`、`assets`、`back_equipment`、`background`、`body`、`camera`、`character`、`classifier`、`constants`、`converter`、`error`、`model`、`output`、`renderer`、`scene`。
  - `src/animation.rs` 提供无状态 `AnimationPreset` 采样、有状态播放（`SceneAnimation`，所有角色共用一条 `AnimationClock`），以及确定性的 `AnimationSchedule` 帧时刻。
  - `src/classifier.rs` 提供纹理检测、高清倍率推导与自动分类（`inspect_texture`、`classify_texture`）。
  - `src/output.rs` 负责输出意图、路径、格式校验、动画 timing、编码和文件写入（PNG、WebP、GIF、APNG、AVIF）。
  - `src/error.rs` 定义公共 API 统一返回的类型化错误枚举 `EidolonError`。
  - `src/body.rs` 定义持有 Skin 与 classic/slim 几何选择的 `Body`。
  - `src/back_equipment.rs` 定义披风与鞘翅共享的后背装备图集及呈现形式。
  - `src/camera.rs` 为轨道相机计算 view 与 projection 矩阵，支持自定义 target。
  - `src/character.rs` 定义资源所有权、姿势预设和角色变换；Character 始终至少包含 Body 或后背装备。
  - `src/scene.rs` 定义包含多个 `Character` 实体的 `Scene`、场景 AABB 包围盒计算及 `auto_frame_camera` 自动构图。
  - `src/model.rs` 从 `resources/` 加载 classic 与 slim OBJ 模型，支持从文件路径或内存字节加载。
  - `src/converter.rs` 实现单层皮肤图集到双层图集的转换。
  - 私有的 `src/cape.rs` 和 `src/elytra.rs` 使用 skinview3d 图集映射构建 Renderer 持有的网格。
  - 私有的 `src/texture.rs` 上传 PNG 图集，并在需要时自动展开旧版单层 Skin。
  - `src/renderer/` 包含共享的 `wgpu` 渲染器拆分子模块：
    - `mod.rs` — `Renderer` 结构体：无头及窗口化创建、单 Pass 多角色渲染与动态 uniform 分块、公共渲染 API。
    - `background.rs` — 背景 pass 的 uniform（视口/fit/逆 view-projection）与 shader 数学的 CPU 镜像。
    - `nametag.rs` — Minecraft / Unifont 文本光栅化、标签缓存几何与 billboard 变换。
    - `pipeline.rs` — 基于嵌入式 WGSL 着色器构建 wgpu 渲染管线。
    - `readback.rs` — GPU → CPU 缓冲区复制（处理行对齐 padding）、映射读取为 `ImageBuffer`。
    - `uniforms.rs` — 各身体部件 uniform 数据及动态 uniform 缓冲区切分（每 chunk 最多 16 个角色）、绘制顺序控制（`PartId`、`PART_CONFIGS`）。
  - `benches/performance_benchmark.rs` 定义覆盖分辨率缩放、场景变化、资源加载、图像处理、动画采样以及静态/动画导出的 Criterion 基准测试套件。
- `crates/cli` (`eidolon-cli`)：命令行程序二进制（`eidolon`）。
  - `src/main.rs`：31 行精简入口，初始化日志并分发子命令。
  - `src/args.rs`：使用 Clap 定义参数结构体与枚举（`Cli`、`Command`、`SceneArgs`、`ViewportArgs`、`RenderAnimationArgs`）。
  - `src/commands.rs`：处理 `render`、`convert` 和 `identify` 子命令的执行逻辑，支持 `--scene-config`。
  - `src/preview.rs`：基于 `winit` 和 `wgpu` surface 实现桌面端交互式预览窗口循环、公共播放时钟与角色选择。
  - `src/scene.rs`：解析场景通用状态、JSON/TOML 场景配置解析、关节/装备姿态覆盖和相机参数。
- `crates/wasm` (`eidolon-wasm`)：WebAssembly 绑定与 `@eidolonmc/wasm` npm 包。
  - `src/lib.rs`：WASM 模块入口、日志与 panic hook 初始化、重导出。
  - `src/classifier.rs`：`inspect_texture` JS 绑定，返回 `JsTextureReport`。
  - `src/renderer.rs`：`CanvasRenderer` 的 JS 绑定：实时 WebGPU 画布呈现，角色、动画与相机方法，以及离屏截图。
  - `src/scene.rs`：画布背后的场景（角色 ID、公共动画时钟、自动取景），不依赖浏览器类型，可在本机测试。
  - `src/error.rs`：把 `EidolonError` 转换为 JavaScript 收到的消息。
- `examples/rust`：依赖 `eidolon-core` 的 Rust 调用示例。
- `examples/wasm`：基于 Vite 的 Web 端交互演示与自动化评测套件。
- `examples/server`：常驻高性能 HTTP 离屏皮肤渲染微服务，具备工作线程池、LRU 内存图片缓存，并提供与 SkinRenderMC 1:1 即插即用兼容的 HTTP API。

## 渲染流程

执行 `cargo run -- render ...` 时，流程如下：

1. `crates/cli/src/main.rs` 与 `args.rs` 将命令行参数解析为 `Command::Render`。
2. `commands.rs` 调用 `scene::scene_state_and_camera_from_scene` 解析与资源无关的场景状态和 `Camera`。
3. `Renderer::new` 创建无窗口 `wgpu` device、queue、渲染管线，并加载两套 OBJ 模型。
4. `Renderer::load_body` 读取 PNG Skin，必要时转换旧版图集，上传后返回绑定当前 Renderer
   上下文的 `Body`。CLI 再构造 Character，并可选加载共享后背装备图集作为披风或鞘翅。
5. `output::write_output` 解析输出路径和意图，向 Renderer 请求一帧或多帧 RGBA 数据，
   然后写入 PNG、WebP、GIF 或 Animated WebP。扩展名调整会保留父目录，并返回最终写入路径。

每个离屏帧由 Renderer 创建 render target 并提交 render pass。私有的 `renderer::readback`
模块随后执行第二次有序提交：将完成的 texture 复制到 mapped buffer、移除行 padding，并返回
RGBA 像素。native 为 `Renderer::render` 同步等待 map，wasm 为 `Renderer::render_async`
异步等待；两个 adapter 共用相同的 layout 校验和去 padding 实现。

设置 `Character::nametag` 后，Renderer 会将单行文本光栅化为 GPU 资源并存入该 Character；
克隆 Character 时通过 `Arc` 共享缓存资源。之后通过不受光照影响的 billboard 管线绘制。锚点先变换玩家碰撞箱并计算场景空间 AABB，再放在 AABB 水平中心的最高点
上方。碰撞箱高度为 1.8 个世界单位，默认间距为 0.5 个单位。
默认先绘制 25% 透明度且忽略深度的遮挡层，再绘制正常深度测试层；
`nametag_see_through = false` 会跳过第一层。

`preview` 使用同一套场景数据和渲染管线，但 `Renderer::new_windowed` 会创建窗口 surface，
`render_scene_frame` 每帧提交到 swapchain。

`render` 与 `preview` 把 `<皮肤 PNG>` 和 `--scene-config` 都加载为同一个 `LoadedScene`：`Scene`、
`SceneAnimation` 与关节覆盖。单个皮肤就是只含一个角色的场景。配置里没有 `camera` 块时先自动取景，
再依次应用 `--view` 和显式的 `--cam-*`。预览中的平移只移动 `Camera::target`，不移动角色；
WASM 的 `pan_character` 绑定则移动角色的世界坐标 `position`。

`SceneAnimation` 持有一条 `AnimationClock`，并为每个角色保存 `AnimationPreset`、起始时的时钟位置和
`LoopMode`。时钟只推进位置；每个角色自己决定循环还是停在最后的姿势，改变一个角色不影响时钟和其他角色。
CLI 与 WASM 绑定共用这一模型。角色从各自姿势的代表帧开始，静态渲染
显示的就是这一帧，preview 也初始暂停在这一帧。`render --animate` 使用 `AnimationSchedule` 在所有角色的
公共周期内均匀采样，在 frame producer 中应用
显式 Posture 覆盖，逐帧渲染并交给 `output::write_output`。GIF 延迟和 WebP 时间戳仍属于
output adapter，并使用累计取整避免漂移；Renderer 仍然只负责单帧渲染。

## 模型与皮肤约定

内置 OBJ 文件需要包含以下对象名：

- `Head`、`Hat Layer`
- `Body`、`Body Layer`
- `Right Arm`、`Right Arm Layer`
- `Left Arm`、`Left Arm Layer`
- `Right Leg`、`Right Leg Layer`
- `Left Leg`、`Left Leg Layer`

`SkinType::Classic` 使用 `resources/classic.obj`；`SkinType::Slim` 使用 `resources/slim.obj`。
纹理使用 nearest 采样，以保持 Minecraft 皮肤像素边缘清晰。

## 坐标与角度说明

- 相机 yaw 和 pitch 使用角度制。
- `Camera::scale` 是正数缩放值，实现为镜头变焦：相机轨道半径固定，数值越大视场角越窄
  （限制在 1~120 度），因此放大不会加剧透视。
- 角色旋转使用 Euler 角，顺序为 X、Y、Z。
- 姿势字段使用角度制。部分字段按中立 Minecraft 姿势解释，例如头部和腿部 pitch 在渲染器中会
  以 `90` 度为基准偏移。
- `body_pitch` 会让整个角色绕模型中心旋转。两片鞘翅共享中央上背连接点 `(0, 1.5, 0.125)`；两翼共用 pitch，yaw 和 roll 描述左翼，右翼取镜像值。局部 XYZ 欧拉角按上游的 `Rz × Ry × Rx` 矩阵顺序组合。`FLYING` 使用 `20°` pitch 和 `60°` 开合角。

## 当前限制

- Skin 与后背装备图集可从 PNG 路径或 PNG 字节加载。
- 披风与鞘翅共享一个 2:1 后背装备图集（64×32 或等比例高清图集），由
  `BackEquipmentKind` 选择呈现形式；两者都可以脱离 Body 独立渲染。
- Character 的 GPU 资源绑定创建它们的 Renderer。克隆通过 `Arc` 共享不可变 GPU 资源；
  另一个 Renderer 必须重新加载资源。
- nametag 仅支持单行，最多渲染 64 个 Unicode 字符。
- 渲染器需要可用的 `wgpu` 后端。无窗口渲染同样需要创建 GPU adapter。
