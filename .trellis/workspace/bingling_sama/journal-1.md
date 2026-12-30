# Journal - bingling_sama (Part 1)

> AI development session journal
> Started: 2026-11-14

---



## Session 1: check 纹理规则集方案确认与 spec 草稿
<!-- trellis-session: v=2 fp=4b9ff3287b36d777 -->

**Date**: 2026-12-09
**Task**: check 纹理规则集方案确认与 spec 草稿
**Branch**: `main`

### Summary

确认 check 命名与素材规范口径、面级 UV 用于 error、矩形口径作 info、三级 error/warn/info、cape.partial_alpha 归 warn、check 提供 --strict；新增 render --strict 只查 error 部分的需求方向。产出 UV 区域表、规则表、诊断码与样本期望矩阵草稿。
Topics: [.trellis/research/check-texture-rules.md](../../research/check-texture-rules.md)

### Main Changes

- 新增 .trellis/research/check-texture-rules.md 方案草稿
- 按 26.3 ModelPart.Cube 公式生成 classic/legacy/cape 六面 UV 坐标表

### Git Commits

(No commits - planning session)

### Testing

- [OK] 用 resources 四张 PNG 逐像素推演规则命中与退出码

### Status

[OK] **Completed**

### Next Steps

- 明确 render --strict 命名与语义、--kind 默认值、slim 区域表核实、HD 与 PNG 范围


## Session 2: check 规则集：kind 必需、check-texture 改名、HD 缩放与 slim 核实
<!-- trellis-session: v=2 fp=04f536a385720a47 -->

**Date**: 2026-12-09
**Task**: check 规则集：kind 必需、check-texture 改名、HD 缩放与 slim 核实
**Branch**: `main`

### Summary

确认 skin/cape 规则集分开讨论；render/preview 开关改名 --check-texture 并覆盖披风输入；--kind 必需且取 classic-skin/slim-skin/cape；HD 作为 warn 且其余规则自动缩放；核实 26.3 slim 手臂 texOffs 与 classic 相同仅 w=3。草稿已更新并暴露 cape 规则集无 alpha 类 error 的问题。
Topics: [.trellis/research/check-texture-rules.md](../../research/check-texture-rules.md)

### Main Changes

- 更新 .trellis/research/check-texture-rules.md：拆 skin/cape 规则集、新增 slim 区域表与 HD 自动缩放节

### Git Commits

(No commits - planning session)

### Testing

- [OK] 按 PlayerModel.createMesh(slim=true) 推导四个手臂 box 的六面坐标并写入区域表

### Status

[OK] **Completed**

### Next Steps

- 定 cape 规则集是否补 error、overlay_fully_opaque 粒度与阈值、renderer_row17 归属、slim+64x32 组合


## Session 3: check 规则集收口：kind 简化、披风只拦尺寸、elytra 合并、issue #36
<!-- trellis-session: v=2 fp=dcdeecade78a505b -->

**Date**: 2026-12-09
**Task**: check 规则集收口：kind 简化、披风只拦尺寸、elytra 合并、issue #36
**Branch**: `main`

### Summary

确认 --kind classic|slim|cape；披风/elytra 同一规则集且接受纯 cape；--check-texture 对披风只拦 64x32 整数倍尺寸；overlay_fully_opaque 取整体粒度+严格全255；cape.renderer_row17 移除并另开 issue #36 修渲染器 UV。核实 MC 26.3 对 slim+64x32 不拒绝但手臂错位。
Topics: [.trellis/research/check-texture-rules.md](../../research/check-texture-rules.md)

### Main Changes

- 创建 GitHub issue #36 跟踪 cape.rs 底面 UV 修正
- 更新 .trellis/research/check-texture-rules.md：收口已确认决策、合并 cape/elytra 规则集

### Git Commits

(No commits - planning session)

### Testing

- [OK] 核实 PlayerModelType.byLegacyServicesName 与 processLegacySkin 对 slim+64x32 的处理链

### Status

[OK] **Completed**

### Next Steps

- 定 slim+64x32 是否判 error；补 elytra 精确面坐标；HD 下 info 抑制


## Session 4: check 纹理规则集方案收敛定稿
<!-- trellis-session: v=2 fp=a6f4ea34d6e0d78d -->

**Date**: 2026-12-09
**Task**: check 纹理规则集方案收敛定稿
**Branch**: `main`

### Summary

最后三项决策确定：slim+64x32 判 error；HD 下相关项都作为 warn 且规则按 scale 缩放、只认 PNG 其它格式 error、支持 --ignore 按 ID 忽略与 --level 输出过滤；elytra 精确面坐标写入区域表。草稿升级为方案定稿，无阻塞决策点，附实现清单。
Topics: [.trellis/research/check-texture-rules.md](../../research/check-texture-rules.md)

### Main Changes

- .trellis/research/check-texture-rules.md 升级为方案定稿，新增 elytra 六面坐标、texture.format/texture.dimensions 门槛、--ignore/--level 契约与实现清单

### Git Commits

(No commits - planning session)

### Testing

- [OK] 由 crates/core/src/model/elytra.rs 的归一化 UV 推得六面像素矩形并用 Turtle_Cape.png 验证：510px 中 205px 不透明、无半透明

### Status

[OK] **Completed**

### Next Steps

- 按实现清单落 crates/core check 模块与 crates/cli 三处接线，验收 cargo test -p eidolon-core -p eidolon-cli


## Session 5: 拆分 #20 并讨论 #46 预设视角方案
<!-- trellis-session: v=2 fp=204bb29b2bb4bc0f -->

**Date**: 2026-12-17
**Task**: 拆分 #20 并讨论 #46 预设视角方案
**Branch**: `main`

### Summary

拆分 issue #20 为 #45（camera pan）、#46（预设视角）、#47（背景/全景）并挂 0.0.7 milestone；讨论 #46：确认无快照基建但 CI 已有 llvmpipe 软渲染、参考 AnimationPreset/Posture 模式、定案枚举位置/视角值/target 不动/CLI 优先级/WASM 错误处理；调研写入 .trellis/research/preset-views.md
Topics: [.trellis/research/preset-views.md](../../research/preset-views.md)

### Git Commits

(No commits - planning session)

### Status

[OK] **Completed**


## Session 6: issue #59 纹理解码分配上限：PNG 白名单 + 解码前尺寸预检 + 解码器 limits
<!-- trellis-session: v=2 fp=e029182b84f22739 -->

**Date**: 2026-12-19
**Task**: issue #59 纹理解码分配上限：PNG 白名单 + 解码前尺寸预检 + 解码器 limits
**Branch**: `main`

### Summary

实现并验证 issue #59 安全修复：assets.rs 增加 PNG-only 白名单（ICO 魔数显式拒绝）、decode_png_limited（零分配 IHDR 预检 + 1024/16MiB 解码上限）、validate_skin_dimensions 与披风 16x 上限、from_image 兜底校验；server 两处 is_slim 切换受限解码；core 单测矩阵 + /render 与 /scene/render 放大攻击集成测试；fmt/clippy/workspace 测试全绿，wasm32 check 通过。
Topics: [.trellis/research/texture-decode-limits.md](../../research/texture-decode-limits.md)

### Main Changes

- crates/core/src/assets.rs: PNG/ICO 魔数、MAX_HD_SCALE=16、validate_skin_dimensions、decode_png_limited、decode_skin_image；RawSkin/RawCapeAtlas 接受限解码，from_image 兜底校验
- examples/server/src/model.rs: is_slim 两处切换 eidolon_core::assets::decode_skin_image
- 测试：core 单测 13 项、server model 8 项、main.rs 放大攻击集成测试；cargo test --workspace --tests 全绿

### Git Commits

(No commits - planning session)

### Status

[OK] **Completed**


## Session 7: issue #59 修复收尾：from_file 全管线受限解码 + 集成测试钉死 422
<!-- trellis-session: v=2 fp=b44cd33b49acec1a -->

**Date**: 2026-12-19
**Task**: issue #59 修复收尾：from_file 全管线受限解码 + 集成测试钉死 422
**Branch**: `main`

### Summary

按代码评审意见收紧：RawSkin/RawCapeAtlas 的 from_file 改为读字节后走 decode_png_limited 全管线（关闭 512 MiB 默认上限缺口）；decode_png_limited 魔数检查改 starts_with 并先于长度检查（裸 4 字节 ICO 前缀也命中专属错误）；皮肤 scale 报错文案去掉错误的 1024x1024 括注；集成测试断言从 4xx 收紧为 422。新增 from_file 解码上限单测与短 ICO 前缀用例。fmt/clippy/workspace 全量测试/wasm32 check 全绿。
Topics: [.trellis/research/texture-decode-limits.md](../../research/texture-decode-limits.md)

### Main Changes

- crates/core/src/assets.rs: from_file 走受限管线；starts_with 魔数检查；文案修正；from_file_applies_decode_limits 新测试
- examples/server/src/main.rs: 集成测试断言钉死 422

### Git Commits

(No commits - planning session)

### Status

[OK] **Completed**
