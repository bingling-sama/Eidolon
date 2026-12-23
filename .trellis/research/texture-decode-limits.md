# 纹理解码分配上限（issue #59，已实现）

> 状态：**已实现并验证**（`cargo test --workspace --tests -- --test-threads=1` 全绿）。封死两类资源耗尽：解码像素数无上限（放大攻击）与 ICO 容器绕过 PNG 分配上限。父 issue #57 的另一子项（fetcher 10 MB 字节上限）不在本范围。

## 已确认结论

- **ICO 绕过属实**：`image 0.25.10` 的 ICO 解码器对内嵌 PNG 构造 `PngDecoder::new(r)`（等价 `Limits::no_limits()`），且 `IcoDecoder` 未实现 `set_limits`，外部 limits 传不进去。因此**唯一可靠封堵是 PNG 魔数白名单 + ICO 魔数显式拒绝**，不 fork、不 pin。
- **放大算术属实**：`Limits::default()`（max_alloc=512 MiB）只约束解码分配，`to_rgba8` 输出不计数；宽高默认无上限。
- `image 0.25.10` 的 `ImageReader::with_format` 是**关联函数**（`with_format(reader, format)`）不是 builder 方法；`limits(&mut self)` 返回 `()`，需先绑定 reader 再调用。

## 实现契约（crates/core/src/assets.rs）

| 项 | 值 |
|---|---|
| `PNG_SIGNATURE` | `89 50 4E 47 0D 0A 1A 0A`；唯一接受的容器 |
| `ICO_SIGNATURE` | `00 00 01 00`（ICONDIR）；命中即拒绝并给 ICO 专属错误 |
| `MAX_HD_SCALE` | 16 |
| `MAX_TEXTURE_DIMENSION` | 1024（64 × 16） |
| `MAX_DECODE_ALLOC` | 16 MiB |

- `decode_png_limited(bytes, validate)`：长度 <8 拒 → ICO 魔数拒 → 非 PNG 拒 → `with_format(Png).into_dimensions()`（零分配读 IHDR）→ `validate(w,h)` → 重建 reader 带 `Limits { max_image_width/height = 1024, max_alloc = 16 MiB }` 再 `decode()`。语义上限与解码器严格上限同值。
- `decode_skin_image`（pub）：`decode_png_limited` + `validate_skin_dimensions`。皮肤契约：宽 ≥64 且 64 倍数、方形或 2:1、HD ≤16×（≤1024×1024）。宽高比较用 `saturating_mul` 防 IHDR 恶意数值溢出。
- `validate_cape_atlas_dimensions`：原有 64×32 整数倍判据之上补 `scale ≤ 16`（≤1024×512）。
- 接线：`RawSkin::from_memory`、`RawCapeAtlas::from_memory` 走受限解码；`RawSkin::from_image` 开头补 `validate_skin_dimensions`（L4 兜底）；`RawSkin::from_file` / `RawCapeAtlas::from_file` 改为读文件字节后走同一 `decode_png_limited` 管线（与 `from_memory` 语义一致，不再用 `image::load` 默认 512 MiB 上限）；`ImageFormat` 导入去 `cfg(not(wasm32))`（wasm32 check 已过）。
- `examples/server/src/model.rs`：`SceneCharacterQuery::is_slim` 与 `RenderQuery::is_slim` 两处 `image::load_from_memory` 切换为 `eidolon_core::assets::decode_skin_image`，探测失败返回 `false`（拒绝发生在渲染时 `from_memory` 报错）。

## 兼容性影响（行为变化）

1. 非 PNG 皮肤/披风（JPEG/WebP）从可过格式猜测变为明确拒绝。
2. >16× HD 皮肤（如 2048×2048）拒绝。
3. 非 64 倍数/非方形或 2:1 的皮肤从可渲染变为报错（此前 `RawSkin` 无校验），CLI 本地用户受影响。

## 测试落点

- core 单测（`assets.rs`）：`validate_skin_dimensions` / `validate_cape_atlas_dimensions` 数字矩阵；ICO 容器（ICONDIR+ICONDIRENTRY+内嵌 PNG 手工拼装）、8×8192 灰度 PNG、17× 超限、JPEG、截断输入；正常 64×64 皮肤 / 128×64 披风不回归。
- server 集成测试（`main.rs`）：本地 fixture 服务（axum）吐恶意字节，`POST /render` 与 `POST /scene/render` 各对 ICO 与放大 PNG 断言 **422**（RenderError→UNPROCESSABLE_ENTITY）；`RenderWorkerPool::new(1, …)` 需 headless renderer 可初始化（CI 用 llvmpipe，仓库约定与 camera_presets 一致为硬失败）。
- `model.rs`：`is_slim` 对两类恶意字节返回 false 不 panic；classic/slim 自动探测不回归。

## 限制与否定

- 不改 `fetcher.rs` 的 10 MB 字节上限（#57 另一子项）、不改 `error.rs`（复用 `EidolonError::Texture`）、不 fork/pin 上游 image。
- `classifier.rs` 的 `image::load_from_memory` 不在此 issue 范围，未动。
- 已知环境现象：core lib 测试多线程并行时进程退出会 SIGSEGV（Mesa/OSMesa 驱动析构竞态，与本次改动无关），CI 已固定 `--test-threads=1`。
