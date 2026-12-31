# 命令行参考

Eidolon 提供一个可执行程序，包含五个子命令：`render`、`preview`、`convert`、`identify`、`check`。

## Render

将皮肤渲染为静态图片或动画文件（无窗口）。

```bash
cargo run -- render [选项] <皮肤 PNG> [输出]
```

选项：

- `[输出]` 静态输出接受 `.png`/`.webp`；动画输出接受 `.gif`/`.webp`/`.apng`/`.avif`。静态默认
  `output.png`，`--animate` 时默认 `output.webp`。也可用 `-o/--output` 指定
- `--scene-config <PATH>` 场景配置文件路径（JSON 或 TOML）。提供时 `<皮肤 PNG>` 省略，且与
  `<皮肤 PNG>` 互斥；此时输出只能用 `-o/--output` 指定（否则默认 `output.png`/`output.webp`）
- `-o, --output <PATH>` 输出路径，等价于位置参数 `[输出]`；与位置参数 `[输出]` 互斥。使用
  `--scene-config` 时必须用它指定输出
- `--width <PX>` 输出宽度（像素）。默认：`800`
- `--height <PX>` 输出高度（像素）。默认：`600`
- `--animate` 输出所有角色的一个完整动画周期，而不是单帧
- `--fps <1..60>` 动画帧率，默认 `30`；需要 `--animate`
- `--speed <0.25..4.0>` 动画速度，默认 `1.0`；需要 `--animate`
- `--loop-count <N>` 循环元数据，`0` 表示无限循环；需要 `--animate`
- `--slim` 使用 Alex 风格 3px 手臂；默认使用 Steve 风格 4px 手臂
- `--nametag <TEXT>` 在模型头顶渲染 Minecraft 风格玩家名；默认不显示
- `--disable-nametag-see-through` 让被场景几何遮挡的 nametag 像素完全隐藏；默认以低透明度显示
- `--cape <PNG>` 使用指定的后背装备图集渲染披风；没有默认图集，省略时不渲染
- `--elytra <PNG>` 使用 2:1 披风图集（64×32 或等比例高清图集）渲染鞘翅；与 `--cape` 互斥
- `--hide-inner` 隐藏所有基础皮肤网格；不能与 `--scene-config` 同时使用
- `--hide-outer` 隐藏所有外层覆盖网格；不能与 `--scene-config` 同时使用
- `--hide-parts <PARTS>` 隐藏部件两层；值为 `head`、`body`、`right-arm`、`left-arm`、`right-leg`、`left-leg`，可用逗号分隔
- `--cape-pitch <DEG>` 覆盖所选姿势的披风角度；默认使用姿势自带角度
- `--elytra-pitch <DEG>` 覆盖所选姿势的鞘翅 pitch；默认使用姿势自带角度
- `--elytra-spread <DEG>` 覆盖所选姿势的鞘翅开合角；默认使用姿势自带角度
- `--view <PRESET>` 正交预设视角：`front`、`back`、`left`、`right`、`top`、`isometric`；不选则为透视投影
- `--cam-yaw <DEG>` 相机 yaw。默认：`180`
- `--cam-pitch <DEG>` 相机 pitch。默认：`90`
- `--cam-zoom <FLOAT>` 相机缩放（须在 0.1–10），改变画面放大率，不移动相机。默认：自动取景，框住所有角色
- `--background-image <PATH>` 在角色之后的 2D 背景图（PNG/JPEG/WebP/…）；与 `--panorama` 互斥
- `--panorama <PATH>` 随相机 yaw/pitch 旋转的 equirectangular 全景/天空盒（忽略平移）；与 `--background-image` 互斥
- `--background-fit <cover|contain|stretch>` 背景图填充模式（需要 `--background-image`）。默认：`cover`
- `--posture <idle|walk|run|wave|fly>` 动作类型。`fly` 会展开左右鞘翅。默认：`idle`
- `--head-yaw <DEG>` 覆盖头部 yaw
- `--head-pitch <DEG>` 覆盖头部 pitch
- `--left-arm-roll <DEG>` 覆盖左臂 roll
- `--left-arm-pitch <DEG>` 覆盖左臂 pitch
- `--right-arm-roll <DEG>` 覆盖右臂 roll
- `--right-arm-pitch <DEG>` 覆盖右臂 pitch
- `--left-leg-pitch <DEG>` 覆盖左腿 pitch
- `--right-leg-pitch <DEG>` 覆盖右腿 pitch
- `--pos-x <FLOAT>`、`--pos-y <FLOAT>`、`--pos-z <FLOAT>` 角色位置，默认 `0`
- `--rot-x <DEG>`、`--rot-y <DEG>`、`--rot-z <DEG>` 角色旋转，默认 `0`

示例：

```bash
cargo run -- render resources/bingling_sama.png output.png \
  --width 1024 --height 768 --cam-yaw 210 --cam-pitch 90 --cam-zoom 1.2

cargo run -- render resources/bingling_sama.png --cape cape.png --cape-pitch 25
cargo run -- render resources/bingling_sama.png --elytra cape.png --elytra-pitch 18 --elytra-spread 45
cargo run -- render resources/bingling_sama.png --nametag Steve
cargo run -- render resources/bingling_sama.png --nametag Steve --disable-nametag-see-through
cargo run -- render resources/bingling_sama.png --hide-outer
cargo run -- render resources/bingling_sama.png --hide-parts body,right-arm,left-arm,right-leg,left-leg
cargo run -- render --scene-config scene.json -o output.png

# 角色之后的 2D 背景图（与 --panorama 互斥）
cargo run -- render resources/bingling_sama.png --background-image bg.png --background-fit contain

# 随相机旋转的 equirectangular 全景
cargo run -- render resources/bingling_sama.png --panorama sky.jpg --cam-yaw 90 --cam-pitch 60
```

输出格式由扩展名推断。输出路径不能包含 `..` 路径片段。

`--posture` 与 `AnimationPreset` 使用完全相同的名称，并由静态渲染、动画渲染和窗口预览共用。
静态渲染采用代表帧；Walk 和 Run 采用四分之一周期，其他动作采用相位 0。添加 `--animate`
后，输出必须为 `.gif`、`.webp`、`.apng` 或 `.avif`，尺寸不超过 `2048×2048`。显式关节、披风或鞘翅覆盖会在
每帧采样后应用。Animated WebP 与 APNG 使用无损 RGBA 编码；AVIF 编码带 alpha 的动画 AV1 序列；GIF 量化为 256 色调色板，超过 256 种唯一色的帧采用 Floyd-Steinberg 抖动。

`--animate` 会让场景中每个角色按各自的 `posture` 运动，并从代表帧开始。输出持续到所有角色都回到该帧：
单角色为该动作的一个周期，多角色为各周期的最小公倍数，速度为 1 时最长 12 秒。

在场景配置里给角色写 `"loop": false`，它的动作只播放一次，之后停在最后的姿势，动画输出时也停到输出结束。默认为 `true`。

```bash
eidolon render skin.png walk.gif --animate --posture walk
eidolon render skin.png fly.webp --animate --posture fly --elytra cape.png --fps 60 --speed 1.5
eidolon render skin.png run.apng --animate --posture run
eidolon render skin.png dance.avif --animate --posture dance
```

### 场景配置格式

通过 `--scene-config <配置文件路径>` 进行多角色场景渲染或预览时，支持 JSON 或 TOML 格式。仓库根目录提供了规范的 JSON Schema 描述文件：`schemas/scene.json`。

`scene.json` 示例：

```json
{
  "camera": {
    "yaw": 200.0,
    "pitch": 80.0,
    "zoom": 1.2,
    "target": [0.0, 1.0, 0.0]
  },
  "characters": [
    {
      "texture": "steve.png",
      "skinType": "classic",
      "position": [-1.0, 0.0, 0.0],
      "animation": "walk",
      "nametag": "Steve",
      "backEquipment": { "texture": "cape.png", "kind": "cape" }
    },
    {
      "texture": "alex.png",
      "skinType": "slim",
      "position": [1.0, 0.0, 0.0],
      "animation": "wave",
      "nametag": "Alex"
    }
  ]
}
```

如果配置文件中省略了 `camera` 块，渲染器会自动根据场景所有角色的合并包围盒进行自动取景构图（auto-frame）。
直接传入 `<皮肤 PNG>` 时按只含该角色的场景处理，取景方式相同。

`characters` 至少要有一个角色，空列表会在加载时报错。

可选 `background` 块设置场景背景。`color`、`image`、`panorama` 三键恰好取一；image/panorama
路径相对配置文件所在目录解析。显式 `--background-image` / `--panorama` 标志会覆盖配置里的背景。

```json
{
  "background": { "image": { "texture": "bg.png", "fit": "contain" } },
  "characters": [{ "texture": "steve.png" }]
}
```

```json
{
  "background": { "color": [0.09, 0.11, 0.13, 1.0] },
  "characters": [{ "texture": "steve.png" }]
}
```

```json
{ "background": { "panorama": "sky.jpg" }, "characters": [{ "texture": "steve.png" }] }
```

`fit` 为 `cover`（默认）、`contain`、`stretch`；`contain` 的信箱区域露出底色；`color` 为 0.0–1.0 的
RGBA 浮点数组；全景跟随相机 yaw/pitch 旋转，忽略平移（轨道目标点）。

无论使用 `<皮肤 PNG>` 还是 `--scene-config`，`render` 与 `preview` 都支持 `--view` 和 `--cam-*` 参数。
先取配置相机或自动取景结果，
然后套用预设（仅更新角度与投影，不改目标点和缩放），最后按轴应用显式的 `--cam-yaw`、`--cam-pitch`
以及显式的 `--cam-zoom`（绝对值，不是相对自动取景结果的倍数）。不指定预设时仍为透视投影。`top` 正对下方；`isometric` 从高于水平面
35.264° 的斜上方俯视（yaw 为 225°，pitch 约 125.264°）。由于仰角为 pitch 减 90°，
三轴等比缩短要求 pitch 为 `90° + asin(1/√3)`。若使用 60°，相机会从下方仰视。

## Preview

打开实时预览窗口。

```bash
cargo run -- preview <皮肤 PNG> [选项]
# 或通过场景配置文件启动：
cargo run -- preview --scene-config scene.json
```

`preview` 支持与 `render` 相同的场景、相机、姿势和视口选项，但不包含输出路径与格式。
窗口初始显示 `--posture` 对应动画的代表帧并保持暂停；按 `Space` 后会从同一帧开始播放该动作。
场景中的每个角色播放各自 `posture` 配置的动作。

使用 `--scene-config` 时，初始窗口尺寸取自场景的 `viewport`。单张皮肤默认使用 800×600。
`--width` 和 `--height` 只覆盖各自指定的维度。例如，300×200 的场景加上 `--width 400` 后会请求
400×200 的窗口。合并后的请求沿用场景尺寸限制，宽高各为 1 至 8192 像素。
如果窗口管理器调整了尺寸，相机会按窗口实际的物理像素宽高进行初始自动取景。

在预览窗口中，按住鼠标左键拖拽可旋转，按住右键拖拽（或 Shift+左键拖拽）可平移，滚动滚轮可缩放。
所有角色共用一条时钟：`Space` 播放/暂停，左右方向键按 30fps 单帧 seek，`-`/`+` 调整速度。
所有角色都播放完后自动停止，再按 `Space` 从头播放。
数字键 `1–5` 把选中角色切换为 Idle、Walk、Run、Wave、Fly 并从相位 0 开始，时钟和其他角色不受影响。
默认选中第一个角色，`Tab`/`Shift+Tab` 选择下一个或上一个；有多个角色时，选中的角色会染成金色。

窗口默认使用不透明深色背景。加上 `--transparent` 会把背景改为逐像素透明：Windows 上走
DirectComposition 交换链，macOS 与 Wayland 使用窗口自带的透明合成，X11 需要合成器（无合成器时
透明区域显示为黑色）。

示例：

```bash
cargo run -- preview resources/bingling_sama.png --slim --cam-yaw 200
cargo run -- preview resources/bingling_sama.png --cape cape.png
cargo run -- preview resources/bingling_sama.png --elytra cape.png
cargo run -- preview resources/bingling_sama.png --nametag Steve
cargo run -- preview resources/bingling_sama.png --posture walk
cargo run -- preview resources/bingling_sama.png --transparent
cargo run -- preview resources/bingling_sama.png --background-image bg.png --background-fit cover
cargo run -- preview resources/bingling_sama.png --panorama sky.jpg
```

## Convert

将旧版单层皮肤图集转换为正方形双层图集。

```bash
cargo run -- convert <INPUT> [OUTPUT]
```

参数：

- `<INPUT>` 输入 PNG（宽度必须是高度的两倍）
- `[OUTPUT]` 输出 PNG 路径。默认：`output.png`

示例：

```bash
cargo run -- convert old_skin.png new_skin.png
```

## Identify

识别并分析 Minecraft 纹理（皮肤、披风、鞘翅），检测其尺寸、高清倍率以及是否支持自动升级。

```bash
cargo run -- identify [选项] <纹理 PNG>
```

参数与选项：

- `<纹理 PNG>` 待分析纹理的 PNG 文件路径
- `--json` 以 JSON 格式输出分析结果（默认输出易读文本）

仅接受 PNG 输入（按魔数判断，与扩展名无关），解码上限为单边 1024px；其他容器与超限输入以退出码 2 失败。

示例：

```bash
cargo run -- identify resources/bingling_sama.png
```

输出示例：

```text
File: resources/bingling_sama.png
Kind: SkinDoubleLayer
Dimensions: 64x64
HD: false (scale 1x)
Auto-upgradeable: false
Description: Modern 1.8+ double-layer player skin (standard resolution)
```

以 JSON 格式输出：

```bash
cargo run -- identify resources/bingling_sama.png --json
```

## Check

按分级规则集校验纹理是否符合 Minecraft 素材规范。与 `identify`（分类识别）不同，`check` 判断的是「素材是否按规范制作」：判据只使用 UV 布局与 alpha 通道，不读取 RGB 内容，也不改写图片或做 `single2double` 转换。

```bash
eidolon check <纹理 PNG> --kind classic|slim|cape [--json] [--strict]
             [--ignore <ID>]... [--level error|warn|info]
```

参数与选项：

- `<纹理 PNG>` 待校验纹理的 PNG 文件路径
- `--kind <KIND>` 纹理类型，必填：`classic`、`slim` 或 `cape`（披风与鞘翅共用同一规则集）
- `--json` 以 JSON 格式输出 findings
- `--strict` 将 warn 也视为失败（退出码 1）
- `--ignore <ID>` 完全跳过指定规则 ID（扫描、判定与退出码均不参与），可重复
- `--level <LEVEL>` 仅显示该级别及以上的 findings，只过滤输出，不改变判定与退出码，默认 `info`

**退出码**：`0` 通过；发现 error 时为 `1`（`--strict` 下发现 warn 也为 `1`）；参数、读取或解码失败为 `2`（包括无法解码的字节、ICO 容器与单边超过 1024px 的纹理）。

规则集概览：

- 前置门槛（所有类型通用）：`texture.format`（error，实际解码格式非 PNG，按文件头判定）；`texture.dimensions`（error，`classic` 接受 64×64 / 64×32 及 HD 倍率，`slim` 仅接受 64×64 及 HD 倍率，`cape` 接受 64×32 整数倍）
- 皮肤规则集：`skin.base_alpha_not_opaque`（error）、`skin.overlay_fully_opaque`（warn）、`skin.unused_uv_nontransparent`（warn，hack 区排除仅对 2:1 布局生效）、`skin.legacy_hat_hack`（warn）、`mc.base_alpha_rewritten`（info 陈述式，HD 下提为 warn）、`texture.hd_scale`（warn）
- 披风/鞘翅规则集：`cape.partial_alpha`（warn）、`cape.region_empty`（warn）、`atlas.elytra_region_present`（info 陈述式，鞘翅区缺失是合法输入）、`texture.hd_scale`（warn）

info 级别为陈述式：开启时无条件输出一条事实陈述（`count` 为 0 也照常输出），且永不参与退出码（包括 `--strict`）。

示例：

```bash
eidolon check resources/bingling_sama.png --kind classic
```

输出示例：

```text
File: resources/bingling_sama.png
Kind: classic
Dimensions: 64x64
Scale: 1
Result: OK (0 error, 0 warn, 1 info)
[info] mc.base_alpha_rewritten: 416 pixel(s) in the setNoAlpha rectangles have alpha != 255 (first at (0,0) alpha=0)
```

JSON 输出（`--json`）包含 `kind`、`width`、`height`、`scale`、`findings`（含 `id`、`severity`、`region`、`count`、`first_pixel`、`message`）与 `summary`；`first_pixel` 为 `{"x","y","alpha"}` 对象，无命中像素时为 `null`。`--level` 只过滤 `findings` 与文本行，`Result` 行与 JSON `summary` 始终反映完整判定。

## 帮助

使用 `--help` 查看最新的完整选项列表。

排查渲染或资源加载问题时，可以启用日志：

```bash
RUST_LOG=info cargo run -- render resources/bingling_sama.png
```

常见错误见 `troubleshooting_zh-CN.md`。
