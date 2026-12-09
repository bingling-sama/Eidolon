# check 纹理规则集（方案定稿）

> 状态：**已收敛，待实现**。无阻塞决策点。技术依据为 Minecraft Java Edition 26.3 反编译源码（Mojang 官方映射），以及本仓库 `resources/` 四张样本的逐像素实测。渲染器 UV 修正由独立 issue [#36](https://github.com/bingling-sama/Eidolon/issues/36) 跟进。

## 目标与边界

- 新增 `check` 子命令，按分级规则集判断材质是否符合**素材规范**；`identify` 仍负责分类与模型推断。
- 判据只用 UV 与 alpha，**不读 RGB、不看内容**；只读原图，不改图，不先做 `single2double` 转换。
- 语义基准是「素材是否按 MC 规范制作」，而不是「MC 加载时会不会兜底接受」。
- **skin 规则集与 cape/elytra 图集规则集分开定义，互不串用**；区域表按 kind 各存一份。
- `--kind` 必需，不做类型/模型推断，也不做候选匹配。

### 源码依据

- `SkinTextureDownloader.processLegacySkin`：只接受 `width == 64 && (height == 32 || 64)`；`setNoAlpha(0,0,32,16)`、`setNoAlpha(0,16,64,32)`、`setNoAlpha(16,48,48,64)` 三块强制 alpha=255；`doNotchTransparencyHack(32,0,64,32)`：任一 `alpha < 128` 则原样返回，否则把全区 alpha 清零。64×32 一律按 4px 手臂做 12 次 `copyRect` 镜像补齐，**不看 model 元数据**。
- `SkinManager.TextureCache.registerTexture`：仅 `type == Type.SKIN` 时做上述处理；CAPE / ELYTRA 独立缓存、原样加载。`PlayerModelType.byLegacyServicesName(...getMetadata("model"))`：模型来自档案元数据；`SLIM("slim","slim")` / `WIDE("wide","default")`，未知或 null 一律 `WIDE`。**模型与贴图尺寸完全无关**。
- `PlayerCapeModel.createCapeLayer` + `ModelPart.Cube`：`texOffs(0,0)` 的 `10×16×1` 盒体，UV scale `(1.0, 0.5)` 等效 64×32 图集；`CapeLayer` 用 `RenderTypes.entitySolid`。
- `PlayerModel.createMesh(scale, slim)`：**slim 与 classic 的 texOffs 完全相同，只有手臂 `w=3` 而非 `4`**；`right_arm (40,16)`、`left_arm (32,48)`、`right_sleeve (40,32)`、`left_sleeve (48,48)` 均为 `3×12×4`；腿与身体不变。
- MC 本体对 `slim` + 64×32 不拒绝也不报错，但 legacy 转换产出 4px 手臂布局、slim 模型按 3px 采样 → 手臂纹理错位。本方案按「素材规范」口径判 error。

## 已确认决策

| 决策 | 结论 |
|---|---|
| 命令名 / 语义 | `check` + 「素材规范」严格口径 |
| error 规则的区域口径 | 面级 UV；`setNoAlpha` 矩形块口径只作信息类规则 |
| 严重级别 | 三级 `error` / `warn` / `info` |
| `cape.partial_alpha` | warn |
| `check --strict` | 提供；warn 也算失败 |
| 规则表组织 | skin / cape-elytra 分开；区域表按 kind 各存一份 |
| `--kind` | **必需**，取值 `classic` / `slim` / `cape`；取消 `--model` 与候选匹配 |
| render / preview 开关 | **`--check-texture`**，覆盖 `--cape` 与 `--elytra` 输入，preview 同样提供 |
| HD | `texture.hd_scale` 为 warn；HD 下相关项都作为 warn，其余规则按 scale **自动缩放** |
| 输入格式 | **只认 PNG**，其它格式 error |
| 规则开关 | 支持 `--ignore <ID>` 按 ID 忽略；支持 `--level` 输出过滤 |
| 披风的 `--check-texture` | **只拦尺寸**：尺寸不为 `64×32` 整数倍即 error，其余 warn/info 不拦 |
| elytra | 与披风同一文件、同一规则集；精确面坐标写入区域表；**必须接受无 elytra 区的纯 cape 材质** |
| `skin.overlay_fully_opaque` | 整体粒度（6 个 overlay 部位合起来判一次） + 严格全 255；局部实心不报 |
| `slim` + 64×32 | **error**（`slim` 只接受 `64×64` 及其 HD 倍率） |
| `cape.renderer_row17` | 从规则集移除；渲染器 UV 修正由 issue #36 独立跟进 |

## 命令契约

```text
eidolon check <texture> --kind classic|slim|cape [--json] [--strict]
                        [--ignore <ID>]... [--level error|warn|info]
eidolon render  ... [--check-texture]
eidolon preview ... [--check-texture]
```

一条规则 = `{ id, severity, applies(kind, dims, model), regions, predicate }`；`predicate` 只接受 alpha 统计（`all == 255`、`any != 255`、`count(0<a<255)`、`all_transparent` 等）。一次扫描按区域累计 `count` 与 `first_pixel`，命中即产出一条 finding；输出 findings 列表而非布尔值。

| 入口 | 跑哪些级别 | 退出码 |
|---|---|---|
| `check` | error + warn + info | error≥1 → 1，仅 warn/info → 0 |
| `check --strict` | error + warn + info | error≥1 或 warn≥1 → 1 |
| `--check-texture`（render / preview） | **仅 error** | error≥1 → 1，拒绝渲染/预览、不产出文件 |
| 参数、读文件、解码错误 | — | 2 |

- `--ignore <ID>` 可重复：被忽略的规则完全不参与扫描、判定与退出码，三个入口都生效。
- `--level error|warn|info`：只输出该级别及以上的 findings，**仅过滤展示，不改变判定与退出码**。
- `--check-texture` 对每个输入**原图**分别按其规则集检查：皮肤用已有 `--slim` 推导 `classic` / `slim`（`crates/cli/src/args.rs:145`），披风用 `SceneArgs.cape`（`crates/cli/src/args.rs:157`）、鞘翅用 `SceneArgs.elytra`（`crates/cli/src/args.rs:161`，与 cape 互斥），两者都走 cape/elytra 规则集。校验必须放在读原图之后、走 `RawSkin::from_image` 之前。
- PNG 判定以解码得到的实际格式 / PNG 文件头为准，不以扩展名为准（`RawSkin::from_file` 已固定 `ImageFormat::Png`）。

`--json` 输出：`{"kind","width","height","scale","findings":[{"id","severity","region","count","first_pixel"}],"summary":{"error":n,"warn":n,"info":n}}`。

## UV 区域表

矩形写作 `(x0,y0)-(x1,y1)`，右/下开区间；由 `ModelPart.Cube` 六面公式 `down=(x+d,y,x+d+w,y+d)`、`up=(x+d+w,y,x+d+2w,y+d)`、`west=(x,y+d,x+d,y+d+h)`、`north=(x+d,y+d,x+d+w,y+d+h)`、`east=(x+d+w,y+d,x+d+w+d,y+d+h)`、`south=(x+d+w+d,y+d,x+d+2w+d,y+d+h)` 推得。

### classic 64×64 base

| box | texOffs | w×h×d | down | up | west | north | east | south |
|---|---|---|---|---|---|---|---|---|
| head | (0,0) | 8×8×8 | (8,0)-(16,8) | (16,0)-(24,8) | (0,8)-(8,16) | (8,8)-(16,16) | (16,8)-(24,16) | (24,8)-(32,16) |
| torso | (16,16) | 8×12×4 | (20,16)-(28,20) | (28,16)-(36,20) | (16,20)-(20,32) | (20,20)-(28,32) | (28,20)-(32,32) | (32,20)-(40,32) |
| right_arm | (40,16) | 4×12×4 | (44,16)-(48,20) | (48,16)-(52,20) | (40,20)-(44,32) | (44,20)-(48,32) | (48,20)-(52,32) | (52,20)-(56,32) |
| right_leg | (0,16) | 4×12×4 | (4,16)-(8,20) | (8,16)-(12,20) | (0,20)-(4,32) | (4,20)-(8,32) | (8,20)-(12,32) | (12,20)-(16,32) |
| left_arm | (32,48) | 4×12×4 | (36,48)-(40,52) | (40,48)-(44,52) | (32,52)-(36,64) | (36,52)-(40,64) | (40,52)-(44,64) | (44,52)-(48,64) |
| left_leg | (16,48) | 4×12×4 | (20,48)-(24,52) | (24,48)-(28,52) | (16,52)-(20,64) | (20,52)-(24,64) | (24,52)-(28,64) | (28,52)-(32,64) |

### classic 64×64 overlay

| box | texOffs | w×h×d | down | up | west | north | east | south |
|---|---|---|---|---|---|---|---|---|
| hat | (32,0) | 8×8×8 | (40,0)-(48,8) | (48,0)-(56,8) | (32,8)-(40,16) | (40,8)-(48,16) | (48,8)-(56,16) | (56,8)-(64,16) |
| torso | (16,32) | 8×12×4 | (20,32)-(28,36) | (28,32)-(36,36) | (16,36)-(20,48) | (20,36)-(28,48) | (28,36)-(32,48) | (32,36)-(40,48) |
| right_arm | (40,32) | 4×12×4 | (44,32)-(48,36) | (48,32)-(52,36) | (40,36)-(44,48) | (44,36)-(48,48) | (48,36)-(52,48) | (52,36)-(56,48) |
| right_leg | (0,32) | 4×12×4 | (4,32)-(8,36) | (8,32)-(12,36) | (0,36)-(4,48) | (4,36)-(8,48) | (8,36)-(12,48) | (12,36)-(16,48) |
| left_arm | (48,48) | 4×12×4 | (52,48)-(56,52) | (56,48)-(60,52) | (48,52)-(52,64) | (52,52)-(56,64) | (56,52)-(60,64) | (60,52)-(64,64) |
| left_leg | (0,48) | 4×12×4 | (4,48)-(8,52) | (8,48)-(12,52) | (0,52)-(4,64) | (4,52)-(8,64) | (8,52)-(12,64) | (12,52)-(16,64) |

### slim 64×64（已核实，替换上表四个手臂 box）

`PlayerModel.createMesh(..., slim=true)` 的 texOffs 与 classic 相同，仅 `w=3`；其余 box 沿用 classic 表。

| box | texOffs | w×h×d | down | up | west | north | east | south |
|---|---|---|---|---|---|---|---|---|
| right_arm | (40,16) | 3×12×4 | (44,16)-(47,20) | (47,16)-(50,20) | (40,20)-(44,32) | (44,20)-(47,32) | (47,20)-(51,32) | (51,20)-(54,32) |
| left_arm | (32,48) | 3×12×4 | (36,48)-(39,52) | (39,48)-(42,52) | (32,52)-(36,64) | (36,52)-(39,64) | (39,52)-(43,64) | (43,52)-(46,64) |
| right_sleeve | (40,32) | 3×12×4 | (44,32)-(47,36) | (47,32)-(50,36) | (40,36)-(44,48) | (44,36)-(47,48) | (47,36)-(51,48) | (51,36)-(54,48) |
| left_sleeve | (48,48) | 3×12×4 | (52,48)-(55,52) | (55,48)-(58,52) | (48,52)-(52,64) | (52,52)-(55,64) | (55,52)-(59,64) | (59,52)-(62,64) |

slim 手臂 box 分别止于 x=54 / 46 / 54 / 62，右侧多出的列为未采样区。

### legacy 64×32 base

取 classic base 的 `head`、`torso`、`right_arm`、`right_leg` 四行；无 overlay 面集合。`slim` + 64×32 由 `texture.dimensions` 判 error。

### cape 64×32（`10×16×1`，texOffs `(0,0)`）

| down | up | west | north | east | south |
|---|---|---|---|---|---|
| (1,0)-(11,1) | (11,0)-(21,1) | (0,1)-(1,17) | (1,1)-(11,17) | (11,1)-(12,17) | (12,1)-(22,17) |

两个端面都在第 0 行，第二条端面为 `x ∈ [11,21)`；`crates/core/src/model/cape.rs:73` 从第 17 行采样底面，由 issue #36 修正。

### elytra 64×32（由 `crates/core/src/model/elytra.rs:57` 的归一化 UV 乘 64/32 推得）

| 面 | 矩形 | 面 | 矩形 |
|---|---|---|---|
| +X side | (34,2)-(36,22) | -X side | (22,2)-(24,22) |
| top face | (24,0)-(34,2) | bottom face | (34,0)-(44,1) |
| +Z exterior | (36,2)-(46,22) | -Z interior | (24,2)-(34,22) |

实测 `Turtle_Cape.png` 的 elytra 六面共 510 px，其中 205 px 不透明、无半透明；**-Z interior 面 200 px 全透明**。这印证 elytra 区缺失/局部空白是合法输入，不产生任何级别的 finding。

### 辅助区域

- `setNoAlpha` 矩形块（信息类规则用）：`(0,0)-(32,16)`、`(0,16)-(64,32)`、`(16,48)-(48,64)`。
- 旧版 hack 区：`(32,0)-(64,32)`；**须从 `skin.unused_uv_nontransparent` 中排除**。
- UV 空隙：每个 box 有 `2 × depth²` 个不被采样的像素（头部 128，其余各 32）。

### HD 自动缩放

- `scale = width / 64`；要求 `width % 64 == 0`、`height % 32 == 0` 且 `width/64 == height/32`，与 `crates/core/src/assets.rs:265` 一致。skin 双层为 `64s × 64s`，2:1 为 `64s × 32s`。
- 所有区域矩形与辅助区域**乘 scale**；判据在放大后的区域上逐像素成立；`count` / `first_pixel` 用物理坐标，可附逻辑坐标。
- `texture.hd_scale`（warn）：`scale > 1` 时命中，报告倍率。MC 客户端 `processLegacySkin` 只接受 `64×(32|64)`，HD 是项目扩展能力。
- **HD 下相关项都作为 warn**：`mc.base_alpha_rewritten` 在 `scale > 1` 时由 info 提为 warn，改述为「按基准尺寸换算，`setNoAlpha` 对应区域内 `alpha != 255` 的像素数」（MC 不会加载 HD 图，继续作 info 会误导）。其余规则级别不变，按 scale 缩放后正常执行。

## 规则表

前置门槛（所有 kind 通用，不通过则不做区域匹配）：

| ID | 级别 | 判据 |
|---|---|---|
| `texture.format` | error | 解码实际格式非 PNG |
| `texture.dimensions` | error | `classic`：`64×64` / `64×32` 及 HD 倍率；`slim`：仅 `64×64` 及 HD 倍率；`cape`：`64×32` 整数倍。cape 判据可复用 `validate_cape_atlas_dimensions` |

### skin 规则集（`classic` / `slim`）

| ID | 级别 | 适用 / 区域 | 判据 | 依据 |
|---|---|---|---|---|
| `skin.base_alpha_not_opaque` | error | base 面集合（64×64 六个 box / 64×32 四个 box） | 任一 `alpha != 255` | `setNoAlpha` 三块，按面精确化 |
| `skin.overlay_fully_opaque` | warn | **整个** overlay 面集合（仅 64×64） | 全部 `alpha == 255`（严格） | 整块画布被填满才算；局部实心不报 |
| `skin.unused_uv_nontransparent` | warn | 未被面集合覆盖的像素（UV 空隙 + 未用区），**排除旧版 hack 区** | 任一 `alpha != 0` | 未采样像素常见误填；64×32 的 hack 区是合法内容 |
| `skin.legacy_hat_hack` | warn | 旧版 `(32,0)-(64,32)` | 全部 `alpha >= 128` | 触发 `doNotchTransparencyHack` 会清空该区 alpha |
| `mc.base_alpha_rewritten` | info（HD 下 warn） | `setNoAlpha` 三块矩形 | 报告 `alpha != 255` 的像素数 | 只陈述 MC 加载/换算行为 |
| `texture.hd_scale` | warn | 全图 | `scale > 1` | 见「HD 自动缩放」 |

### cape / elytra 图集规则集（`cape`）

同一文件、同一规则集；`--cape` 与 `--elytra` 输入都用这套。**elytra 区缺失或全透明不产生任何 finding**。

| ID | 级别 | 适用 / 区域 | 判据 | 依据 |
|---|---|---|---|---|
| `cape.partial_alpha` | warn | 披风六面 + elytra 六面（存在内容时） | 任一 `0 < alpha < 255` | `CapeLayer` 用 `RenderTypes.entitySolid`；官方样本为二值 alpha |
| `cape.region_empty` | warn | 披风六面 | 全部 `alpha == 0` | 只提示不算错 |
| `atlas.elytra_region_present` | info | elytra 六面 | 存在非透明像素 | 仅陈述；缺失不报 |
| `texture.hd_scale` | warn | 全图 | `scale > 1` | 见「HD 自动缩放」 |

**`--check-texture` 对这套规则集只拦尺寸与格式**（`texture.dimensions` / `texture.format`）；以上 warn/info 一律不拦，尺寸合法但半透明、空披风等照常渲染。

## 样本期望矩阵（实测推演，可作验收用例；四张均为 scale=1、PNG）

| 样本 | `--kind` | 命中 findings | exit | `check --strict` |
|---|---|---|---|---|
| `bingling_sama.png` | `classic` | `I mc.base_alpha_rewritten` 416 | 0 | 0 |
| `undefinedR2.png` | `classic` | `W skin.unused_uv_nontransparent` 256（首个 `(56,16,255)`）、`I` 288 | 0 | 1 |
| `SSSSSteven.png` | `classic` | `E skin.base_alpha_not_opaque` 3（首个 `(10,17,253)`）、`W skin.unused_uv_nontransparent` 1、`I` 355 | 1 | 1 |
| `Turtle_Cape.png` | `cape` | 无 | 0 | 0 |

补充：`SSSSSteven.png` 若按 cape 规则集检查，`cape.partial_alpha` 会命中 1 个像素 `(19,16,6)`；`Turtle_Cape.png` 披风六面 362 px 全为 0/255，elytra 六面 205 px 不透明、无半透明。额外验收用例：`slim` + `64×32` → `E texture.dimensions`；非 PNG 输入 → `E texture.format`；`--ignore` / `--level` 的 CLI 单测。

## 实现清单

1. `crates/core` 新增 `check` 模块：区域表（按 kind / model 分组 + HD 缩放）、规则表（ID / severity / predicate）、`Report` 与 `Finding`、入口 `check_image(image, kind, opts) -> Report`（`opts` 含 `levels`、`ignore`）。
2. `crates/cli/src/args.rs`：新增 `Check { texture, kind, json, strict, ignore, level }`；`Render` / `Preview` 加 `--check-texture`。
3. `crates/cli/src/commands.rs`：新增 `run_check`；`run_render` / `run_preview` 在读原图后、走 `RawSkin::from_image` 之前调 error-only 检查。
4. `crates/cli/src/main.rs`：match 接线。
5. 测试：区域表与规则表单测、上表样本矩阵、`--ignore` / `--level` / `--strict` / `--check-texture` CLI 单测、slim+64×32 与非 PNG 的 error 用例。验收 `cargo test -p eidolon-core -p eidolon-cli`（workspace 成员含 `eidolon-core`、`eidolon-cli`、`eidolon-wasm`）。
6. 文档：`--help`、文本与 JSON 输出示例。
7. 独立 issue #36 修 `crates/core/src/model/cape.rs:73`，不纳入本方案实现。

## 限制与否定

- 不读 RGB、不做内容/图案判断、不做相似度或模型推断。
- 不改写图片、不生成修正后的贴图；旧版皮肤在**原图**上按 legacy 规则检查，不先转 64×64。
- `--kind` 必需，不做候选匹配；skin 与 cape/elytra 规则集互不串用。
- elytra 区缺失是合法输入，不产生任何级别的 finding。
- `--level` 只过滤展示，不改变判定与退出码；`--ignore` 完全移除规则。
- info 项永不参与退出码，包括 `--strict`（HD 下提为 warn 的 `mc.base_alpha_rewritten` 除外）。
- `--check-texture` 只跑 error 部分，不输出 warn/info。
- `cape.rs:73` 的 UV 修正不在 check 规则集内。
- 上表区域坐标以 Java 26.3 为准；不同版本的模型 UV 变化未覆盖。
