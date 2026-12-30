# Eidolon 架构 / API / 入口对齐审查与以 core 为中心的重构方案

审查基线：`f9b1b04`（2026-12-28），workspace 版本 `0.0.6-alpha.0`。
审查范围：`crates/core`、`crates/cli`、`crates/wasm`、`examples/wasm`（Studio）、`examples/server`（HTTP）、`examples/rust`、`schemas/scene.json`、`docs/`、ADR。
严重度：**P0** 正确性/安全/数据损坏，须立即修；**P1** 契约不一致或结构性缺陷，在本轮重构中处理；**P2** 文档漂移、命名与卫生问题。

---

## 一、审查结论

1. **分层方向正确，但 core 只是“渲染引擎”，不是“领域中心”。** core 已拥有 GPU、资源、输出编码、动画时钟和 `EidolonError`，各入口不直接碰 shader。但“如何描述一个场景”（场景配置 DTO、枚举字符串、默认值、取值范围、相机预设、slim 识别、可见性解析）没有统一归属，于是 CLI、WASM、server 各写了一份，并且已经出现了行为分歧。
2. **core 内部有两处结构性缺口，是入口重复实现的根源：**
   - `Scene`（`crates/core/src/scene.rs:9`）与 `SceneAnimation`（`crates/core/src/animation.rs:290-330`）是两个**按下标平行**的集合，没有稳定的角色 ID，越界还会 panic。于是 WASM 的 `CanvasScene`（`crates/wasm/src/scene.rs:18-28`）手工同步三组数组，CLI 的 `LoadedScene`（`crates/cli/src/scene.rs:271-297`）又包了一层。
   - 没有可序列化的“场景规格”（SceneSpec）类型。场景配置只存在于 CLI（`crates/cli/src/scene.rs:19-152`），`schemas/scene.json` 是孤儿文件，没有被代码引用，也没有一致性测试。
3. **错误语义在出 core 的那一刻丢失了。** core 有 12 个变体的 `EidolonError`，但 CLI 用 `Box<dyn Error>`，WASM 只传 message 字符串（`crates/wasm/src/error.rs:14-17`），server 把所有 core 错误一律包成 422（`examples/server/src/worker.rs:293-683`，`examples/server/src/error.rs:21-35`）。三个入口没有一个能按错误类型分流。
4. **公共 API 面过宽、泄漏实现细节。** 暴露了 `constants` 的 WGSL shader、`model` 的 wgpu `Device`/`Buffer`、`cgmath` 类型、`winit::Window`；`assets::single2double` 与 `converter::single2double` 重复导出；没有 `#[non_exhaustive]`，任何字段新增都是破坏性变更。
5. **治理与文档已和代码脱节。** ADR 0004（accepted）要求把绑定并入 core 的 `wasm` feature，现状完全相反；`docs/architecture.md` 的错误表、模块清单、`THREAT-MODEL.md` 的防护假设都已过时；最近的破坏性 pan 改动（`c38a7be feat(cli)!`）未写入 CHANGELOG。
6. **版本策略：当前处于不稳定测试版（0.0.x alpha），本方案不考虑向后兼容，所有变更直接以 breaking change 落地。** 不保留弃用别名、兼容路由或旧配置迁移；正式的版本演进机制（HTTP 版本前缀、弃用周期、`cargo-semver-checks`）推迟到 1.0 前再建立。

总体判断：不需要推倒重来。需要补一层 **core 领域契约层**（canonical 词汇表、SceneSpec、稳定 ID、ErrorKind），再把三个入口收敛为“协议翻译器”。

---

## 二、问题清单

### P0

| #    | 问题                                                                                                                                                            | 证据                                                                                                                        | 影响                                                                                                                    |
| ---- | --------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| P0-1 | `render --scene-config cfg.toml skin.png` 未给 output 时，位置参数 `skin` 被当作输出路径，会**覆盖源皮肤文件**                                                  | `crates/cli/src/commands.rs:25-29`，`crates/cli/src/args.rs:353-362`                                                        | 用户数据损坏                                                                                                            |
| P0-2 | 使用 `--scene-config` 时，`--posture/--slim/--nametag/--cape/--elytra/--pos-*/--rot-*` 及关节覆盖被**静默忽略**，但背景、相机参数却会覆盖配置                   | `crates/cli/src/args.rs:256-266`，`crates/cli/src/scene.rs:309-319,458`                                                     | 输出与用户预期不符且没有报错                                                                                            |
| P0-3 | server 把全部 core 错误映射为 422，包括 `Gpu`（应为 5xx）；`InvalidValue`/`NotFound` 无对应状态码；500/422/502 的响应体会带出编码器错误、reqwest 错误、上游 URL | `examples/server/src/error.rs:21-35`，`examples/server/src/worker.rs:496,536`，`examples/server/src/fetcher.rs:245-253,295` | 客户端无法正确重试；泄露内部信息                                                                                        |
| P0-4 | server 静默降级：非法 `skinType` 一律当 classic，非法 posture 当 Idle，未知 `hideParts` 被忽略，`format` 只要不是 webp 就当 png；同样的输入在 core/CLI 中会报错 | `examples/server/src/model.rs:98-107,228-229`，`examples/server/src/worker.rs:224-238,529-533`                              | 跨入口契约分歧，拼错的参数被吞掉                                                                                        |
| P0-5 | server 无鉴权、无速率限制、CORS `Any`，队列容量 256 × 单场景 64 MB，峰值内存没有全局上限                                                                        | `examples/server/src/main.rs:54,163-166`，`examples/server/src/handlers.rs:277-285`                                         | 可被放大为内存 DoS；Mojang/LittleSkin 配额会被匿名消耗。它虽是 example，但宣称可直接替换 SkinRenderMC，部署风险是真实的 |

### P1：契约与结构

| #     | 问题                                                                                                                                                                                                                                                                                                                                                                                 | 证据                                                                                                                                                                               |
| ----- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| P1-1  | **WASM 错误只剩字符串**，JS 端只能匹配前缀（README 明文这么建议）；Studio 多处调用没有 try/catch，`inspect_texture` 失败被静默降级                                                                                                                                                                                                                                                   | `crates/wasm/src/error.rs:4-17`，`crates/wasm/README.md:167-171`，`examples/wasm/main.js:386,391,401,601,676-679`                                                                  |
| P1-2  | **core 场景缺稳定 ID**：`Scene` 和 `SceneAnimation` 按下标平行，`remove/switch/set_loop_mode` 越界 panic；WASM 用 `entities`、`next_id`、`SceneAnimation` 三组数组手工同步                                                                                                                                                                                                           | `crates/core/src/scene.rs:9-51`，`crates/core/src/animation.rs:296,311,327`，`crates/wasm/src/scene.rs:18-28,62-95`                                                                |
| P1-3  | **场景规格无单一来源**：CLI DTO、`schemas/scene.json`、WASM 字符串参数、server 两套请求模型各管各的。schema 缺 `projection`，target 无默认值（CLI 缺省 `[0,1,0]`），顶层/camera/character 允许未知字段，背景/可见性却 `deny_unknown_fields`                                                                                                                                          | `crates/cli/src/scene.rs:19-152,375-384`，`schemas/scene.json`，`examples/server/src/model.rs:115-205,273-297`                                                                     |
| P1-4  | **枚举重复定义**：CLI 自建 `PostureCli/BodyPartCli/ViewPresetCli/BackgroundFitCli/KindCli/LevelCli`，只靠测试防漂移；`BodyPartId` 无 `FromStr`，WASM 自写 `parse_body_part`；部位名出现 `right-arm`、`right_arm`、`rightArm` 三种写法；`ViewPreset` 区分大小写，其他枚举不区分                                                                                                       | `crates/cli/src/args.rs:28-122,445-450`，`crates/core/src/visibility.rs:5-12`，`crates/wasm/src/scene.rs:309-322`，`crates/core/src/camera.rs:55-64`                               |
| P1-5  | **命名冲突**：CLI/配置里的 `posture` 实为 `AnimationPreset`，而 core 的 `Posture` 是关节角结构；`--cam-zoom` 对应 `Camera.scale`；`--disable-nametag-see-through` 与 `nametag_see_through` 语义相反；core 自己的 `upload_cape_atlas`、`RawCapeAtlas` 违反 `CONTEXT.md` 的“Back equipment atlas”术语；WASM 的 `clear_character_elytra` 只是 cape 的别名                               | `crates/core/src/character.rs:28-57`，`crates/cli/src/args.rs:244-246`，`crates/core/src/renderer/mod.rs:676`，`crates/wasm/src/renderer.rs:114-127`                               |
| P1-6  | **魔法常量复制**：取景 FOV `60.0` 在 CLI、WASM 中各写一份（core 中是私有常量）；`CHARACTER_CENTER_Y=1.1` 复制了 core 的 2.2/2；server 硬编码 front/back 相机角（`205.54/91.62`、`26.65/89.8`），没有使用 `ViewPreset`；FPS 1..60、speed 0.25..4、尺寸 2048、zoom 0.1..10 在多处重复                                                                                                  | `crates/core/src/camera.rs:97`，`crates/cli/src/scene.rs:355`，`crates/wasm/src/scene.rs:15,75`，`examples/server/src/worker.rs:602-617`，`crates/cli/src/args.rs:173,198,226`     |
| P1-7  | **校验位置错误**：有限值（finite）校验只存在于 WASM；core 的 `Camera`/`Character`/`Camera::pan_offset` 不做校验；CLI 的 `parse_positive_scale` 接受 `inf`，TOML 可写 `nan`；背景色未校验 0..1                                                                                                                                                                                        | `crates/wasm/src/scene.rs:107-181`，`crates/core/src/camera.rs:173-183`，`crates/cli/src/args.rs:158-167`，`crates/core/src/background.rs:103`                                     |
| P1-8  | **领域逻辑下沉不足**：slim 自动识别只在 server（core 的 classifier 不判断 slim）；不透明背景合成在 server 重写；相机轨道/俯仰 clamp/缩放/选择/播放控制只在 CLI `PreviewInteraction`/`PreviewScene` 中                                                                                                                                                                                | `examples/server/src/model.rs:6-26`，`examples/server/src/worker.rs:885-897`，`crates/cli/src/preview.rs:72-238`                                                                   |
| P1-9  | **公共面泄漏**：`cgmath` 类型进入 `Camera`/`Character`/`Scene` 的公共签名，入口被迫直接依赖 cgmath；`Renderer::new_windowed(Arc<winit::Window>)`；`model` 公开 wgpu 资源；`constants` 公开 shader；`assets::single2double` 与 `converter::single2double` 重复；路径参数为 `&str` 而非 `AsRef<Path>`；结构体未标 `#[non_exhaustive]`，`examples/rust` 用字面量构造 `Posture`/`Camera` | `crates/core/src/lib.rs`，`crates/core/src/model/mod.rs:19-229`，`crates/core/src/converter.rs:10`，`crates/core/src/renderer/mod.rs:178,733`，`examples/rust/src/main.rs:112-164` |
| P1-10 | **ADR 0004 与现状矛盾**：ADR 为 accepted，要求删除 `crates/wasm`、在 core 加 `wasm` feature；现实是独立 crate 仍在，core 在 wasm32 上无条件依赖 `wasm-bindgen`/`js-sys`，`readback.rs` 内嵌 `inline_js`                                                                                                                                                                              | `docs/adr/0004-core-wasm-bindings-feature.md`，`crates/core/Cargo.toml:39-46`，`crates/core/src/renderer/readback.rs:109-124`                                                      |
| P1-11 | **CLI 错误处理**：统一 `Box<dyn Error>`；convert/identify 把错误转成字符串再包成 `io::Error`，identify 读失败恒报 NotFound；只有 check 有退出码约定；preview 初始化用 `unwrap/expect`，OOM 退出仍返回 Ok                                                                                                                                                                             | `crates/cli/src/commands.rs:122-138,162-204`，`crates/cli/src/preview.rs:61-63,284-318,430-454`                                                                                    |
| P1-12 | **HTTP 契约内部不一致**：单图路由同时接受 `skinUrl/skin_url/skin`、`cam_yaw/camYaw`，场景路由又是另一套；默认尺寸 `/render` 为 512×512，场景与 CLI 为 800×600；axum 提取器失败返回纯文本，业务错误返回 JSON；缓存键未规范化                                                                                                                                                          | `examples/server/src/model.rs:117-205,300-303,315-419,450-454`，`examples/server/src/handlers.rs:36,359`，`examples/server/src/fetcher.rs:224,276`                                 |
| P1-13 | **状态双源**：Studio 在 JS 中镜像相机、播放（playing/speed/time/loop）、背景色，再每帧从 WASM 回读；`loop` 没有 getter，只能保存在 JS；背景真实色与渲染器内的预览合成色分离                                                                                                                                                                                                          | `examples/wasm/main.js:88-94,171-186,251-254,511-536`                                                                                                                              |
| P1-14 | **破坏性变更未记录**：`c38a7be` 的破坏性改动以及 HEAD 对 pan 深度的修改都未进 CHANGELOG（Unreleased 为空）。测试版阶段可以直接 break，但变更本身仍需可查                                                                                                                                                                                                                             | `CHANGELOG.md:4-8`                                                                                                                                                                 |

### P2：文档与卫生

- `docs/architecture.md`：错误表写成 `Surface(wgpu::SurfaceError)`（实际为自有 `SurfaceError`），漏了 `Image`；`lib.rs` 模块清单缺 `check`、`visibility`；写“Private `src/cape.rs`”，实际在 `model/cape.rs`；“31-line main.rs”实为 57 行。
- `THREAT-MODEL.md:24-29,61`：W1/W2/W4/W6 仍写“无防护”，S2 sink 仍写 `tokio::fs::read`，均已不符合实现（实现更强）。
- `CLAUDE.md` 的 workspace 列表漏了 `examples/server`。
- WASM：只有 `get_character_count` 带 `get_` 前缀；全部方法为 snake_case，没有 `js_name`；生成的 `pkg/package.json` 名为 `eidolon-wasm`，与 `@eidolonmc/wasm` 不一致。
- `examples/rust` 用进程级 `set_current_dir` 规避 OBJ 相对路径（`examples/rust/src/main.rs:37-38`）。
- `Renderer::render_frame` 已 deprecated 但仍保留，测试版阶段应直接删除。

---

## 三、以 core 为中心的重构方案

### 3.1 目标分层

```
┌──────────── adapters（只做协议翻译，不含领域规则）────────────┐
│ cli: clap → SceneSpec + overrides；ErrorKind → exit code      │
│ wasm: JS ↔ SceneSpec / CharacterId；ErrorKind → JS Error.code │
│ server: HTTP DTO / SkinRenderMC 翻译层 → SceneSpec；           │
│         ErrorKind → HTTP status；鉴权、限流、Texture target    │
└───────────────────────────────┬───────────────────────────────┘
                                │ 只依赖下列公开模块
┌──────────────────────── eidolon-core ─────────────────────────┐
│ L1 vocab   canonical 枚举 + FromStr/Display + 取值范围常量      │
│ L1 spec    SceneSpec / CharacterSpec / CameraSpec（serde feature）│
│            validate()、defaults、schema 生成、spec 版本         │
│ L2 scene   Scene{CharacterId → Entry{Character, Animation}}     │
│            SceneController（orbit/pan/zoom/select/playback）    │
│ L2 assets  decode/classify（含 slim 识别）、single2double       │
│ L3 render  Renderer、resources、readback、output 编码           │
│ L0 error   EidolonError(#[non_exhaustive]) + ErrorKind          │
│ internal   model、constants、texture、uniforms（不再 pub）      │
└───────────────────────────────────────────────────────────────┘
```

边界原则：

- **core 不做 I/O 策略、鉴权、网络、CLI 语法、JS 类型。** Texture target 解析、SSRF 防护、缓存、限流、CORS 留在 server；clap 留在 CLI；`wasm-bindgen` 导出留在 `crates/wasm`。
- **凡是“同一输入在两个入口应得到相同结果”的规则，都必须在 core 中且只在 core 中：** 枚举名、默认值、范围、相机预设、取景、slim 识别、可见性、背景合成。
- **core 公共签名只用 core 自有类型或基本类型**（`[f32; 3]` 或自有 `Vec3`），不暴露 cgmath/wgpu/winit；windowed 能力放在 `winit` feature 后，并以 trait 或 `raw-window-handle` 接收窗口。

### 3.2 core 应暴露的 API 与统一规范

**词汇表（`eidolon_core::vocab`，可由现有模块 re-export）**

- 枚举：`SkinType{Classic, Slim}` 及 `SkinSelection{Auto, Fixed(SkinType)}`、`AnimationPreset`、`LoopMode`、`BodyPartId`、`ViewPreset`、`Projection`、`BackgroundFit`、`BackEquipmentKind`、`StaticFormat`/`AnimationFormat`、`CheckKind`、`Severity`。
- 每个枚举统一实现：`FromStr`（大小写不敏感，只接受 canonical 名）、`Display`（输出唯一的 canonical **kebab-case**）、`ALL: &[Self]`、`serde`（feature gate，序列化与反序列化都只用 canonical 名）。
- 范围常量公开：`FPS_RANGE`、`SPEED_RANGE`、`ZOOM_RANGE`、`MAX_ANIMATION_DIMENSION`、`DEFAULT_FOV_DEG`、`CHARACTER_CENTER_Y`、`DEFAULT_VIEWPORT`（统一为 800×600）。

**规格（`eidolon_core::spec`，`serde` feature）**

```rust
#[non_exhaustive]
pub struct SceneSpec {
    pub viewport: Option<Viewport>,
    pub camera: Option<CameraSpec>,      // None → auto frame
    pub background: Option<BackgroundSpec>,
    pub characters: Vec<CharacterSpec>,  // 纹理以 TextureRef 抽象引用
}
impl SceneSpec {
    pub fn validate(&self) -> Result<(), EidolonError>;   // finite、范围、互斥、引用
    pub fn with_overrides(self, o: SpecOverrides) -> Self; // CLI flag / query 合并规则唯一处
}
```

`TextureRef` 在 core 中只是不透明键（`String`）。由入口提供 `TextureResolver`（CLI：文件；server：Texture target；WASM：bytes 表），把键解析为字节，core 再负责 decode、classify 与 upload。所有层级统一 `deny_unknown_fields`。`schemas/scene.json` 改为由 `schemars` 从 `SceneSpec` 生成，CI 校验无漂移。现有配置文件格式直接替换，不做旧格式迁移。

**场景状态（`eidolon_core::scene`）**

- `CharacterId`（不透明、单调递增、不复用）；`Scene` 内部合并 `Character` 与该角色的 `CharacterAnimation`，消除平行数组。
- 所有按 ID 的操作返回 `Result<_, EidolonError::NotFound>`，**不再 panic**；按下标访问的 API 直接删除。
- `SceneController`：`orbit(dx, dy)`、`zoom(factor)`、`pan_camera(px, viewport)`、`pan_character(id, px, viewport)`、`select(id)`、`play/pause/seek/set_speed`。clamp 规则统一在这里，CLI preview 与 WASM 共用。
- `Scene::from_spec(&SceneSpec, &Renderer, &dyn TextureResolver) -> Result<(Scene, Camera)>` 与 `Scene::to_spec()`，后者让 Studio 可以导出配置并与 CLI 互通。

**错误（`eidolon_core::error`）**

- `EidolonError` 加 `#[non_exhaustive]`，新增 `fn kind(&self) -> ErrorKind`。`ErrorKind` 是机器码（`invalid_value`、`not_found`、`invalid_state`、`texture`、`io`、`gpu`、`output`、`surface`……），`as_str()` 输出 snake_case，作为跨入口的错误契约。
- 给 `InvalidValue` 增加结构化上下文（`field`、`reason`），message 不再承担机器语义。
- 映射表在 core 文档中给出，各入口照表实现：

| ErrorKind                            | CLI exit         | HTTP                  | JS `Error.code` |
| ------------------------------------ | ---------------- | --------------------- | --------------- |
| invalid_value / texture / conversion | 2（usage/input） | 400                   | 同名            |
| not_found                            | 2                | 404                   | 同名            |
| invalid_state                        | 1                | 409                   | 同名            |
| io / invalid_path                    | 3                | 400（客户端路径）/500 | 同名            |
| gpu / surface / model                | 4                | 503（可重试）/500     | 同名            |
| output                               | 5                | 500                   | 同名            |

（`check` 命令的 0/1/2 约定保持不变，单独记录。）

**命名规范**

- Rust：遵守 `CONTEXT.md` 术语（`BackEquipmentAtlas`，不叫 cape atlas；`AnimationPreset`，不叫 posture）。`upload_cape_atlas` 直接改名为 `upload_back_equipment_atlas`，`RawCapeAtlas` 直接改名为 `RawBackEquipmentAtlas`。
- 外部协议（JSON 配置、HTTP、JS）：字段统一 **camelCase**，枚举值统一 **kebab-case**；CLI flag 统一 kebab-case，并与字段一一对应（`--zoom` ↔ `camera.zoom`）。`Camera.scale` 直接改名为 `zoom`。
- 布尔一律正向命名（`nametagSeeThrough`），CLI 用 `--no-nametag-see-through` 表达取反。

### 3.3 各入口收敛方式

**CLI**

- `args.rs` 删除 6 个镜像枚举，`ValueEnum` 通过 core 的 `ALL` + `FromStr` 生成（或使用 `value_parser = core::parse::<T>`）。
- `scene.rs` 的 DTO 删除，改为 `SceneSpec::from_path`；flag 统一收集成 `SpecOverrides`，由 `with_overrides` 合并。规则：与 config 同时出现的 flag 一律覆盖 config；不支持覆盖的组合在 clap 层直接报冲突，不再静默忽略（修 P0-2）。
- 有 `--scene-config` 时不再接受位置参数 `skin`，输出只认 `-o/--output` 或第二个位置参数（修 P0-1）。
- `main` 按 `ErrorKind` 映射退出码；preview 改用 `SceneController`，去掉 `unwrap/expect`。

**WASM**

- `CanvasScene` 缩减为 `core::Scene` + `SceneController` 的薄包装，删除平行数组和本地常量。
- 导出名直接改为 camelCase（`#[wasm_bindgen(js_name = ...)]`），不保留 snake_case 旧名；Studio 与 E2E 同步修改。
- 新增 `loadScene(spec: object)`、`toSceneSpec()` 和缺失的 getter（`loop`、`visibility`、`projection`、`nametag`），让 Studio 只把 WASM 当状态源，不再镜像。
- 错误改为抛出 `Error` 对象：`name = "EidolonError"`、`code = kind.as_str()`、`message`，并附 `.d.ts` 联合类型。
- ADR 0004：建议写 ADR 0006 **supersede** 它，结论是“保留 `crates/wasm` 作为唯一绑定 crate，core 不引入 `wasm` feature”。这样符合以 core 为中心、绑定外置的方向，也与现状一致。core 在 wasm32 上对 `wasm-bindgen-futures`/`js-sys` 的依赖只用于异步 readback，属于平台依赖，保持 `pub(crate)`，不对外暴露。

**HTTP server**

- `/render`、`/scene/render` 直接按新契约重写，另加 `/textures/inspect`：请求体就是 `SceneSpec`（JSON），GET 查询参数只是 spec 的扁平映射，删除 snake_case/camelCase 双写；严格校验，未知字段和非法枚举返回 400，响应体统一为 `{ "error": { "code", "message", "field?" } }`，axum 提取器错误也走这个格式（自定义 `Json`/`Query` rejection）。
- SkinRenderMC 路由（`/url/image/{view}`、`/mojang/...`、`/littleskin/...`、`/url/json/all`）是“可直接替换 SkinRenderMC”的产品功能，路径与参数名保留，但收进 `skinrendermc` 模块，只负责把参数翻译成 `SceneSpec`，解析与校验统一交给 core（与 #49 一并处理）。
- 删除 `is_slim_skin`、`resolve_preset_and_time`、硬编码相机角、`apply_opaque_background`，改用 core 的 `SkinSelection::Auto`、`AnimationPreset::representative_time()`、`ViewPreset`、`Background`。
- 错误按 `ErrorKind` 映射状态码，5xx 只返回 `code` + request id，详细信息写日志（修 P0-3）。
- 鉴权与资源（修 P0-5）：可选 `EIDOLON_API_KEYS`（Bearer），配置后才强制；`tower_governor` 按 IP/key 限流；CORS 白名单可配置；加入全局字节预算（`Semaphore`，按纹理字节计）替代单纯的队列长度限制；缓存键使用规范化后的 URL。

**examples/rust**：只用 `Default`/builder/`SceneSpec`；`ModelCatalog` 支持内嵌资源（`include_bytes!`）或显式资源根，去掉 `set_current_dir`。

### 3.4 变更策略

- **测试版阶段直接 breaking**：不保留 `#[deprecated]` 别名、兼容路由、旧配置迁移或 JS 旧方法名。每一步的所有调用方（CLI、WASM、Studio、server、examples、docs、tests）与 core 同一 PR 内一起改完。
- **CHANGELOG**：破坏性提交仍用 `!` 标记，由 git-cliff 生成变更记录；补记 `c38a7be` 与 pan 深度变化。
- **1.0 前再建立版本治理**：HTTP 版本前缀、弃用周期、`cargo-semver-checks`，不在本方案范围内。

---

## 四、落地计划

| 阶段                           | 内容                                                                                                                                                                                                                                    | 主要改动                         | 退出标准                                                                                                              |
| ------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| **0 止血**（约 1 周）          | 修 P0-1~P0-4；P0-5 先加全局字节预算并把 5xx 信息脱敏；同步 `architecture.md`/`THREAT-MODEL.md`/`CLAUDE.md`；写 ADR 0006 supersede ADR 0004；补 CHANGELOG                                                                                | cli、server、docs                | 新增回归测试：config + skin 不覆盖源文件；flag 冲突报错；server 状态码表测试                                          |
| **1 词汇表与错误**（1–2 周）   | core 全部枚举统一 `FromStr`/`Display`/`ALL`（补 `BodyPartId`，`ViewPreset` 改为大小写不敏感）；公开范围常量；slim 识别并入 classifier；`ErrorKind` + `#[non_exhaustive]`；core 层 finite/范围校验；各入口删除重复解析                   | core、全部入口                   | 跨入口**表驱动契约测试**：同一组字符串在 CLI/WASM(native test)/server 中解析结果一致；三个入口均按映射表输出错误      |
| **2 SceneSpec**（2 周）        | core `spec` 模块（serde feature）+ `validate` + `with_overrides` + `TextureResolver`；schema 生成并做 CI 漂移检查；CLI 配置直接切换到新格式；server `/render`、`/scene/render` 重写，SkinRenderMC 路由改为翻译层；WASM 提供 `loadScene` | core、cli、server、wasm、schemas | 仓库内 `scene.json` 样例改写为新格式并通过 loader；**golden 对比**：同一 spec 经 CLI 与 server 渲染出逐像素一致的 PNG |
| **3 稳定 ID 与控制器**（2 周） | core `Scene` 按 `CharacterId` 合并动画；`SceneController`；CLI preview 与 `CanvasScene` 改用它；删除按下标 API                                                                                                                          | core、cli、wasm、Studio          | 越界/失效 ID 只返回 `NotFound`，不再 panic（proptest）；Playwright E2E 全绿；Studio 删除 JS 侧镜像状态                |
| **4 收窄公共面**（1–2 周）     | `model`/`constants`/`assets` 改为 `pub(crate)`；cgmath → 自有类型；`new_windowed` 改用 raw-window-handle；删除 `converter::single2double`，`upload_cape_atlas` 改名；WASM 改 camelCase + Error 对象                                     | core、全部入口                   | `cargo public-api` 输出经评审；examples/rust 只用公开 API 即可编译                                                    |
| **5 server 加固**（1 周）      | 可选 API key、限流、CORS 白名单；schema 漂移检查与 `.d.ts` 快照接入 CI                                                                                                                                                                  | server、CI                       | server 集成测试覆盖鉴权开关与限流                                                                                     |

### 风险点

- **GPU 测试在沙箱中无法运行**（`Parent device is lost`）：阶段 1–4 的 core 测试和快照必须在宿主机或带 GPU 的 CI runner 上跑，否则回归无法验证。
- **快照漂移**：取景常量和相机预设收敛后，如果 server/CLI 原值有细微差异（例如 server 的 `205.54/91.62` 与 `ViewPreset` 是否完全一致），会改变输出。需要先用 golden 测试固化现状，再决定是否接受差异。
- **SkinRenderMC 行为变化**：翻译层改走 core 严格校验后，原先被静默降级的非法参数会变成 400。需要核对 SkinRenderMC 上游对非法参数的行为，再决定是否需要在翻译层显式补默认值。
- **cgmath 替换改动面最大**：放在阶段 4 单独做，按模块拆提交。
- **core 新增 serde 依赖**：必须 feature gate，默认关闭，避免影响纯渲染使用者的编译体积和 wasm 包大小。
- **一次性改动面大**：不保留兼容层意味着每个阶段的 PR 都要同时改 core 与所有入口，需要按阶段拆 PR，避免单个 PR 过大难以审查。

### 验证方式

1. **契约测试矩阵**：`tests/contract/` 下维护枚举字符串表、错误映射表、SceneSpec fixtures，CLI、WASM（native `cfg(test)`）、server 三个入口共用同一份 fixture。
2. **Golden 渲染**：同一 `SceneSpec` 分别经 core 直调、CLI、server `/scene/render` 渲染，结果逐像素一致（复用 `insta` 快照）。
3. **Roundtrip**：`SceneSpec` → JSON → `SceneSpec` → `Scene` → `to_spec()` 前后相等。
4. **健壮性**：对 `Scene`/`SceneController` 做 proptest，覆盖增删角色、切换预设、NaN/inf 输入，要求不出现 panic。
5. **API 面**：CI 运行 `cargo public-api`、schema 漂移检查、`.d.ts` diff。
6. **端到端**：Playwright E2E（Studio）、server 集成测试（状态码、错误体、鉴权开关、限流）、CLI 集成测试（退出码、flag 冲突、不覆盖输入文件）。

### 相关 issue（交叉引用，不是验收前提）

这些是仓库里已有的 open issue，和本审查的发现重叠。列出是为了排期时避免重复修、也避免重构把它们的修复回退掉；不需要等本 issue 全部做完再回头评估，对应阶段落地时一并处理即可。

- #53 preview 读不到文件时 panic：本方案阶段 0/3 的 CLI preview 改动（去掉 `unwrap/expect`、改用 `SceneController`）会直接修掉，在对应 PR 里用 `Closes #53` 关闭。
- #49 Mojang / LittleSkin 接口拒绝合法数值参数：阶段 2 重写 server 查询参数解析和 SkinRenderMC 翻译层时一并修，在对应 PR 里 `Closes #49`。
- #77 server 表单 POST 64 KB 上限：阶段 2 重写 server 请求体解析时一并修，在对应 PR 里 `Closes #77`。
- #68 / #69 WASM 与 core 输入上限：独立的安全工作项，不属于本重构。阶段 1 的 core 校验、阶段 3 的 `SceneController`、阶段 4 收窄 `model` 公共面（#70 的 OBJ `mtllib` panic）与它相邻，动手前先对齐，避免两边改到同一段代码。
- #70 core 资源治理与 API 健壮性：同上，其中 OBJ panic 与公共 API 收窄相关，#70 的 nametag 缓存和 offscreen 保留与本重构无关。
