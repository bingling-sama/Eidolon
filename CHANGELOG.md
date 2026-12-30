# Changelog

All notable changes to Eidolon will be documented in this file.
## Unreleased

- `render` and `preview` now honor previously ignored `--cam-*` flags with `--scene-config`.
  Start with the configured or auto-framed camera, apply `--view`, then override individual axes
  and zoom with explicit flags.

### Features

- *(cli)* Swap preview drag buttons and pan in world units ([c38a7be](https://github.com/bingling-sama/eidolon/commit/c38a7bec2bf04c9a08b72d25d9218a24a91258ff))

### Bug Fixes

- *(cli,wasm)* Measure pan depth at the character's silhouette centre instead of its feet origin ([f9b1b04](https://github.com/bingling-sama/eidolon/commit/f9b1b048135a14a40ebd9dc13dee3f8ceebc6751))

## [0.0.6-alpha.0] - 2026-12-17

### Bug Fixes

- *(server)* Harden request handling against DoS (CodeQL findings) ([dfc1f64](https://github.com/bingling-sama/eidolon/commit/dfc1f64f154edc2eee2553b0e005ca4c228588d7))
- *(cli)* Reflect --strict warnings in the check text verdict ([2437fa7](https://github.com/bingling-sama/eidolon/commit/2437fa7216a9dd5a780b6711c0adc7b7ec1a3466))
- *(release)* Avoid unbalanced quotes inside command-substitution heredoc ([3c670e7](https://github.com/bingling-sama/eidolon/commit/3c670e75833186e3a65a3f7906c2ed350af43ff8))

### CI/CD

- Rework release flow (Rspack-style version derivation, publish-then-tag) ([e8a1365](https://github.com/bingling-sama/eidolon/commit/e8a1365ae659dd2a8ad271c63ef92616d2aa3884))

### Documentation

- *(trellis)* Record release flow rework ([5f479c3](https://github.com/bingling-sama/eidolon/commit/5f479c3ff75abdfa523a14d278e5e439f93ba488))
- *(agents)* Document host-only GPU test environment ([d0cbbcb](https://github.com/bingling-sama/eidolon/commit/d0cbbcbf9406778bb2dbf18df0d543f77c31b0a7))
- Document the check subcommand in the CLI guides ([271b999](https://github.com/bingling-sama/eidolon/commit/271b999a99e458046080fe56a5cb82b44c6b37f2))
- Document the check public API and refresh CLAUDE.md ([718339c](https://github.com/bingling-sama/eidolon/commit/718339c977415005ed9df55edbde663a943a61f3))

### Features

- *(core)* Add check module for tiered texture-spec validation ([798c24b](https://github.com/bingling-sama/eidolon/commit/798c24b0402a97eacac3e5735bd4dcf4b99178a7))
- *(cli)* Add check subcommand with tiered texture validation ([f53d59f](https://github.com/bingling-sama/eidolon/commit/f53d59f15c58dfb0123e0a9dd1e3f61ba649b091))

### Miscellaneous Tasks

- Migrate code formatting to dprint ([6a8fbbf](https://github.com/bingling-sama/eidolon/commit/6a8fbbfacc7184391b135830715eafa191e90834))
- *(docs)* Apply dprint formatting to cli docs ([3c53464](https://github.com/bingling-sama/eidolon/commit/3c5346421173101a9d8c1af7e16e0eff71bb89bf))

### Performance

- *(output)* Replace GIF NeuQuant quantization with quantette Wu + Floyd-Steinberg dithering (#26) ([3f9d70a](https://github.com/bingling-sama/eidolon/commit/3f9d70ab1b569af4e1a22978c533bcca453b718d))

### Refactor

- *(core)* Clarify check region helpers and dedupe the hd-scale rule ([6f02da5](https://github.com/bingling-sama/eidolon/commit/6f02da59bad022c53211ab01b0a8d70996e083c1))

### Styling

- *(core)* Apply rustfmt to check module dimension gate ([33f9bf5](https://github.com/bingling-sama/eidolon/commit/33f9bf59e927ad828b9cc3a187bc89f221288835))

### Testing

- *(core)* Baseline and spike instrumentation for GIF quantizer replacement (issue #26) ([71d91dc](https://github.com/bingling-sama/eidolon/commit/71d91dc8e15cc4dd2d46aaf24beed82a40839a94))

### Build

- *(wasm)* Remove stale nested pnpm-lock.yaml ([65d5153](https://github.com/bingling-sama/eidolon/commit/65d51538fdc5a68fe7db6d47df0ccc48fbbb36f0))

## [0.0.5-alpha.4] - 2026-12-09

### Bug Fixes

- *(output)* Prevent test pixel overflow and resolve clippy warnings ([c85dc53](https://github.com/bingling-sama/eidolon/commit/c85dc53f24a296756c8fc6c8e106bc34a03b08ee))
- *(wasm-example)* Preserve global visibility toggles ([f000090](https://github.com/bingling-sama/eidolon/commit/f000090b9cc9a65c486907f24f17a5123d3c46e2))
- *(model)* Map cape bottom face UVs to vanilla atlas row 0 ([9b52f43](https://github.com/bingling-sama/eidolon/commit/9b52f4320ddf8cd126c3d85e9e9f22d5d2b86a99))

### CI/CD

- Install software graphics drivers without stale apt cache ([17f182a](https://github.com/bingling-sama/eidolon/commit/17f182ab58813e166939fa70cad6a15488416fc4))

### Documentation

- *(spec)* Define body visibility controls ([cb59c72](https://github.com/bingling-sama/eidolon/commit/cb59c72e2e058817c76fe6397de60eaeea7454e8))
- Document body visibility controls ([9d25a98](https://github.com/bingling-sama/eidolon/commit/9d25a984aa3c61f406d2e21f84d0f8401de998c3))
- *(pr)* Audit merge checklist evidence ([263b823](https://github.com/bingling-sama/eidolon/commit/263b82305e25d17455422ba4f2fba3874b54f0c4))
- *(pr)* Record visibility acceptance evidence ([b2a07b2](https://github.com/bingling-sama/eidolon/commit/b2a07b218b06775df50309f3c4478f965e5f36d6))
- *(pr)* Finalize acceptance evidence ([9e7f098](https://github.com/bingling-sama/eidolon/commit/9e7f0987cfc100128337000f9faeabc675e06cb3))
- *(pr)* Correct final test count ([5fa4b0e](https://github.com/bingling-sama/eidolon/commit/5fa4b0ee9e8ab6e052aeae58d7750a6760786fd9))

### Features

- *(core)* Add body part visibility state ([b4b5b59](https://github.com/bingling-sama/eidolon/commit/b4b5b5915b2c22e76e6611f40e9a50b449f5d654))
- *(cli)* Configure body visibility ([c0fe760](https://github.com/bingling-sama/eidolon/commit/c0fe760020d6f2044f4312c7715a7009fd02200b))
- *(wasm)* Expose body visibility controls ([cd3cec6](https://github.com/bingling-sama/eidolon/commit/cd3cec602f1098ba8f845ae86a1a652a3f8be492))
- *(example)* Demonstrate body visibility rendering ([e961092](https://github.com/bingling-sama/eidolon/commit/e961092f4823a00093a113646a09484a5df6d5d6))
- *(server-example)* Expose body visibility options ([dd80669](https://github.com/bingling-sama/eidolon/commit/dd80669a262cc9cd10b10de5c5590aa129e394ba))
- *(wasm-example)* Add body visibility controls ([0ed213c](https://github.com/bingling-sama/eidolon/commit/0ed213cb43dcd9106f5cd2f9dc5bc41e1634d8b7))

### Miscellaneous Tasks

- Adopt mini-trellis memory layer ([40e9bca](https://github.com/bingling-sama/eidolon/commit/40e9bcaefc3b59c031158bf4a82c3054b75b99a9))

### Performance

- *(output)* Optimize AVIF animation export with zero-copy RGBA slice borrowing ([916e9ac](https://github.com/bingling-sama/eidolon/commit/916e9ac6c850673392d7b2b60643ba0b6da96857))
- *(output)* Clarify AVIF benchmark scope and add end-to-end comparison ([1468017](https://github.com/bingling-sama/eidolon/commit/1468017e1bb44f232f83cb6b9863227222d431cc))
- *(benchmark)* Unify frame duration calculation in AVIF comparison benchmark ([dbed2d2](https://github.com/bingling-sama/eidolon/commit/dbed2d2eaa16b79d97ac1b82d560ee2c39c7d4df))
- *(benchmark)* Add empirical heap allocation quantification for AVIF export ([d5b5d03](https://github.com/bingling-sama/eidolon/commit/d5b5d0388100cb9ef1b19a01904c7f35b3c7ac91))
- *(benchmark)* Isolate allocation tracking to test suite and prevent concurrency race ([3660797](https://github.com/bingling-sama/eidolon/commit/3660797aa0e7687b8c9e255c9ef09fd03cbc1dea))
- *(bench)* Extract shared legacy_raw_to_rgba_vec helper ([52eb5af](https://github.com/bingling-sama/eidolon/commit/52eb5af6763495a9f4e85b81a5aa90a80d37e452))

### Refactor

- *(output)* Share avif frame prep between production and test suite ([8911f23](https://github.com/bingling-sama/eidolon/commit/8911f2381632fa7aea0b79a551e406a98b55f63d))
- *(output)* Privatize AVIF prep module and strengthen ISOBMFF & allocation tests ([24cefe5](https://github.com/bingling-sama/eidolon/commit/24cefe54ded9162739a97f0b11ad7e94bedf6f9c))
- *(renderer)* Satisfy visibility loop lint ([c1e0d96](https://github.com/bingling-sama/eidolon/commit/c1e0d96d344e8a233b7129cea4a5ad03a3e02179))

### Styling

- Format tracking allocator and verify exact vector header memory overhead ([26a4c10](https://github.com/bingling-sama/eidolon/commit/26a4c1079c4b6a7bf3da48932c9f1cca363f7c6c))
- Fix rustfmt trailing newline in memory_allocation test ([f80f610](https://github.com/bingling-sama/eidolon/commit/f80f610398a2a0e813d6ebd2fff54dd385e6a17c))

### Testing

- *(perf)* Fix type access and visibility in memory allocation verification ([5a334b0](https://github.com/bingling-sama/eidolon/commit/5a334b0308459c5e6fa22e6e54a1661976a299bc))
- *(output)* Use valid AV1 dimension for end-to-end export correctness test ([31796e4](https://github.com/bingling-sama/eidolon/commit/31796e4c4e2a3f084b93ca406ea88a8488b6fed7))
- *(core)* Verify hidden body rendering ([1c34767](https://github.com/bingling-sama/eidolon/commit/1c3476706515901f980b2ff8b935c2b0debee8c5))
- *(wasm)* Cover body visibility bindings ([ac8b5bf](https://github.com/bingling-sama/eidolon/commit/ac8b5bf75d29bd3dc7e274a5d7773e7a70de82ca))
- Expand body visibility acceptance coverage ([f7ca1bd](https://github.com/bingling-sama/eidolon/commit/f7ca1bd9ef2a0f115c832c93cfc5a2efc97dd892))
- Complete visibility lifecycle coverage ([3b2560d](https://github.com/bingling-sama/eidolon/commit/3b2560d5a032703d9d99318d00b78a9e9b78d04b))
- *(core)* Add visibility acceptance instrumentation ([fa9570c](https://github.com/bingling-sama/eidolon/commit/fa9570c27d5efef7bfda2d58eadce5a32bf3ef2a))
- *(cli)* Cover visibility config and preview state ([eb37681](https://github.com/bingling-sama/eidolon/commit/eb3768122f5e3ec98b8a998fb7e89e5fe1df00fd))
- *(cli)* Add headless preview visibility smoke ([1c2a700](https://github.com/bingling-sama/eidolon/commit/1c2a700c49c52d98d79a618013537f79571f87d3))
- *(core)* Accept GitHub Actions Mesa snapshot hash ([9a7256a](https://github.com/bingling-sama/eidolon/commit/9a7256a236e89644ed92389048432be0da557268))

## [0.0.5-alpha.3] - 2026-11-06

### CI/CD

- *(release)* Bump git-cliff-action to v4 ([1edd512](https://github.com/bingling-sama/eidolon/commit/1edd512afc8ab1d357b057748ecbb73fcdcf8404))

## [0.0.5-alpha.2] - 2026-11-06

### CI/CD

- *(release)* Install cross from git main for aarch64 build ([c8ca41c](https://github.com/bingling-sama/eidolon/commit/c8ca41cc38e19eb9b7a6ace42711430cef02a37b))

## [0.0.5-alpha.1] - 2026-11-06

### CI/CD

- Speed up workflows with caching and drop x86_64-apple-darwin ([7280e1f](https://github.com/bingling-sama/eidolon/commit/7280e1f68731ea736d0217139258cea5f476fe07))

## [0.0.5-alpha] - 2026-11-06

### Bug Fixes

- *(server)* Simplify back view custom yaw and document server in workspace layout ([c006adb](https://github.com/bingling-sama/eidolon/commit/c006adb68cba1820c04378b0003bf950bb17e2a8))
- *(server)* Support concurrent character fetch and nametag_see_through field ([9673f5b](https://github.com/bingling-sama/eidolon/commit/9673f5bb71c1a6fdb3b6722a3e66f4d7b2f1ff75))
- *(server)* Resolve clippy warnings on enum variant size and type complexity ([ceb7ad1](https://github.com/bingling-sama/eidolon/commit/ceb7ad11cf66ebefeabe73f1c71f4c0e0494739e))

### CI/CD

- Add separate release workflow for server to GHCR ([55d489f](https://github.com/bingling-sama/eidolon/commit/55d489fbfca77100e2af471857302cd1d7c67409))
- Trigger server docker release automatically on main changes using commit hash ([2c54185](https://github.com/bingling-sama/eidolon/commit/2c54185889956e21577056c907c7c6dd9e508b0e))

### Features

- *(server)* Align dimensions, fakeAnimation posture, camera, and #FFFFFF background with SkinRenderMC ([5e34c17](https://github.com/bingling-sama/eidolon/commit/5e34c173e2cc06822b91b846a836b8f4056c2478))
- *(server)* Update default definition to 2.0 ([882bd9e](https://github.com/bingling-sama/eidolon/commit/882bd9e03b016c4ab9c5ddd7d54cf28062aebf3f))
- *(server)* Add multi-character scene render endpoint ([a1bca6f](https://github.com/bingling-sama/eidolon/commit/a1bca6f2af037867b2c506769ce5519f20d991ea))

### Refactor

- *(server)* Move Dockerfile and docker-compose.yml into examples/server ([29746ba](https://github.com/bingling-sama/eidolon/commit/29746baaff8aafc2cbeaa1372c0b3afed5d8717f))

## [0.0.4-alpha] - 2026-11-03

### Bug Fixes

- Address code review findings for multi-character rendering ([b49c6e1](https://github.com/bingling-sama/eidolon/commit/b49c6e10de197fe7108082053ffdd329987f5191))
- Address review findings for docs, nametag depth, wasm elytra, and config errors ([403e490](https://github.com/bingling-sama/eidolon/commit/403e490c6393159f22db65aa2e7df48d21da0a1b))
- Align auto-framing target centering, sync library docs, and add scene config docs ([f690e8a](https://github.com/bingling-sama/eidolon/commit/f690e8a1f886518b34308ccd0bd7ec45dd07e7d9))
- *(server)* Address review findings for SkinRenderMC compatibility ([7d3d259](https://github.com/bingling-sama/eidolon/commit/7d3d2597ce0b2ff920787c26104849e6950bef01))
- *(server)* Encode query usernames, fix json_all cache headers, and add http tests ([369c334](https://github.com/bingling-sama/eidolon/commit/369c334c47aabc9e46fd09282d6b729fd0954182))
- *(server)* Handle upstream rate limits, fallback missing skin, and fix test worker lifecycle ([bf3ad4f](https://github.com/bingling-sama/eidolon/commit/bf3ad4f37f35f5c9d41840910ce328a779537dfe))
- *(server)* Merge POST query parameters, enforce PNG, and update docs ([9c3b331](https://github.com/bingling-sama/eidolon/commit/9c3b3317e79291a7ddf0f67f848363b3413910c3))
- *(server)* Improve form error handling and unify both view opaque blending ([2dc4173](https://github.com/bingling-sama/eidolon/commit/2dc4173de918abf92f933e2ac5d284d848c9fe4e))
- *(server)* Map Mojang session API 400 status to BadRequest ([f589779](https://github.com/bingling-sama/eidolon/commit/f5897794b31f14a58732379441c9111b1f03d4f5))
- *(server)* Map LittleSkin session API 400 status to BadRequest ([a1c3c23](https://github.com/bingling-sama/eidolon/commit/a1c3c230def8134647d0c8c644071655d62d332a))

### CI/CD

- Support crates.io OIDC Trusted Publishing with fallback token ([c9282e8](https://github.com/bingling-sama/eidolon/commit/c9282e8a1b54f6a4e52c8a1ce8e6c2aa98fe5d31))

### Documentation

- Add package READMEs for eidolon-core, eidolon-cli, and @eidolonmc/wasm ([4c8bc38](https://github.com/bingling-sama/eidolon/commit/4c8bc3856455183a55936a5f08f64bd3daf0ebe7))
- Add multi-character scene preview image ([a57d51f](https://github.com/bingling-sama/eidolon/commit/a57d51fd2d1974650fd13ea3ac900fc9760b92b2))

### Features

- *(core)* Introduce Scene data structure and camera framing helpers ([cadb231](https://github.com/bingling-sama/eidolon/commit/cadb231334a38716c8aabc81b4305196ee682748))
- *(renderer)* Support multi-character rendering in single render pass ([265fc5c](https://github.com/bingling-sama/eidolon/commit/265fc5cfa9dcce79ba8d3a2f90835b217df5f8ef))
- *(cli)* Support multi-character scene configuration and rendering ([d484f84](https://github.com/bingling-sama/eidolon/commit/d484f8495402a4618b784ab0a362b008f793f8fc))
- *(wasm)* Add multi-character entity manipulation API to CanvasRenderer ([4caca82](https://github.com/bingling-sama/eidolon/commit/4caca82b433344c5c7666d3775b1b51266d86f4a))
- *(server)* Add full API compatibility with SkinRenderMC ([0ebe08d](https://github.com/bingling-sama/eidolon/commit/0ebe08d7929d09e0d0b0253d6260c4a82269571c))
- *(server)* Add visual preview image, improve POST parameter parsing, and enhance missing skin fallback ([d2db7c4](https://github.com/bingling-sama/eidolon/commit/d2db7c4221fe7bc343374779c697ba4a55b182a0))

### Refactor

- *(core)* Narrow chunk constants visibility and add buffer scaling unit tests ([3e791a3](https://github.com/bingling-sama/eidolon/commit/3e791a35f9da68537c807c2be7f6b56c0a4facd5))
- *(server)* Relocate preview image, refine JSON sniffing, and handle 400 status ([914ad07](https://github.com/bingling-sama/eidolon/commit/914ad075d207322f6670bb16717b50d9c14c9f4f))
- Scope PR changes strictly to server and restore docs structure ([7720f20](https://github.com/bingling-sama/eidolon/commit/7720f20b91d0382a2491b918d3ee5d90cb91fcab))

### Styling

- Apply cargo fmt across workspace ([c0370d0](https://github.com/bingling-sama/eidolon/commit/c0370d0ef8a46aa2af73a476cee5079d8e42508d))

## [0.0.3-alpha] - 2026-11-02

### Bug Fixes

- Address security issues found during audit ([4c1d5a6](https://github.com/bingling-sama/eidolon/commit/4c1d5a696bfb2abf8bd5a53d263b5d7e189b9c9d))
- *(core)* Resolve clippy and compiler warnings across workspace ([3b9f5f8](https://github.com/bingling-sama/eidolon/commit/3b9f5f84a4e1335ec73a0b04ac715d4225e6df22))
- *(ci)* Sync package-lock.json with vite 8 and playwright upgrade ([9a821dc](https://github.com/bingling-sama/eidolon/commit/9a821dc957c93d13a1ca90170fbfaf1a9b4f1dd6))
- *(ci)* Align windows dependencies, update Docker rust base, and support runner snapshot hash ([a38d498](https://github.com/bingling-sama/eidolon/commit/a38d498a509b562e623a1155ffbb9fd185b21cdf))
- *(model)* Remove the baked per-part rotations from classic.obj ([528ad0e](https://github.com/bingling-sama/eidolon/commit/528ad0ecb3066516cae16673ee619b91afe69cb8))
- *(camera)* Zoom with the lens instead of moving the camera ([06cc196](https://github.com/bingling-sama/eidolon/commit/06cc196c323756038605f48b7900a53195aba028))
- *(animation)* Mirror the arm roll between both arms ([1a41211](https://github.com/bingling-sama/eidolon/commit/1a41211a8238650e2adeb12e16287575cde026ee))
- *(cli)* Keep the preview window attributes immutable off Windows ([de78e00](https://github.com/bingling-sama/eidolon/commit/de78e004c66647c78a095933079be3a9e3b276e4))
- *(cli)* Tighten the composition preview path ([adbe731](https://github.com/bingling-sama/eidolon/commit/adbe7312094f6b5c0dd1ba0180f924754b0364ad))
- *(ci)* Fix crates packaging, npm trusted publishing and macos runner ([5b17efe](https://github.com/bingling-sama/eidolon/commit/5b17efee7a7b8a55011302bcb26b387b42d61a83))

### CI/CD

- Fix wasm build step and futures-channel dependency in deploy workflow ([9e97552](https://github.com/bingling-sama/eidolon/commit/9e975521574477097faad3061bf85ef8e5281950))
- Add CI workflows for Rust, WASM E2E, Docker, and Releases ([68c6c2d](https://github.com/bingling-sama/eidolon/commit/68c6c2d8da213125f27cd08d2cd9335fb038db9c))
- Configure automated release workflow and git-cliff tooling ([ed86cb4](https://github.com/bingling-sama/eidolon/commit/ed86cb4153431d41249c1694c41af1add1ccba04))

### Documentation

- Enhance documentation and improve code clarity ([f3b01bf](https://github.com/bingling-sama/eidolon/commit/f3b01bf0855a7d34e6d1358608b5418f716b0d5c))
- Update README and resources documentation ([182e2de](https://github.com/bingling-sama/eidolon/commit/182e2ded90ef88d061016a5cc8da50cf7da75444))
- Fix typo and align prerequisites across docs ([3ebf99e](https://github.com/bingling-sama/eidolon/commit/3ebf99e9a2c2bcd6805c898c90f44cd8d50e9107))
- Update documentation for clarity and new features ([9afd515](https://github.com/bingling-sama/eidolon/commit/9afd5150a4c5870c88c78a76e82a5e5ae5f09d7d))
- Update documentation for monorepo and modular crate structure ([42fd405](https://github.com/bingling-sama/eidolon/commit/42fd405608c4a8322689a536a4d9658e4d3d394e))
- Add browser compatibility matrix and WebGL2 fallback notes ([b9604ec](https://github.com/bingling-sama/eidolon/commit/b9604ec1aa56988bd318b0a4a18fff90adf6dc1b))
- *(development)* Correct the core unit test count ([86435ee](https://github.com/bingling-sama/eidolon/commit/86435ee57375ee53829cb649ac776914f2cff146))

### Features

- Add new postures and enhance CLI posture handling ([a4ef002](https://github.com/bingling-sama/eidolon/commit/a4ef002622206fd761ab60021a718ccc3c3623a8))
- Add static cape rendering ([9966e5b](https://github.com/bingling-sama/eidolon/commit/9966e5b03ef7cc6b95af3b7754aff0ab9c85d736))
- Add interactive preview camera controls ([b19bb99](https://github.com/bingling-sama/eidolon/commit/b19bb99ab2b8cddaa0c4a8edce146e2cc30e9b61))
- *(wasm)* Add nametag support to web bindings and example ([24a517b](https://github.com/bingling-sama/eidolon/commit/24a517b2174df2c9b66d5c5f9ee2fcbebca685f4))
- *(render)* Switch to pure ambient lighting ([75773d2](https://github.com/bingling-sama/eidolon/commit/75773d2922b67e1772b0645ec4bd281c3497fb67))
- *(renderer)* Switch nametag to minecraft.ttf with 16x16 unifont fallback ([b893744](https://github.com/bingling-sama/eidolon/commit/b893744fe0938844c25fcbe8c041d03a00fb8a67))
- *(wasm)* Redesign studio layout and unify accessory workflow ([1772053](https://github.com/bingling-sama/eidolon/commit/17720538ec7fad0c743d1eac8bbb95cfda6183e8))
- *(classifier)* Add texture classifier across core API, CLI and WASM ([0e1b313](https://github.com/bingling-sama/eidolon/commit/0e1b3133c120b6b4a6841331548ebdf51a8f2091))
- *(wasm)* Add export format selection support ([aa8f96b](https://github.com/bingling-sama/eidolon/commit/aa8f96b78cc27e55206a53270aeed0aecbe0aafe))
- *(output)* Add APNG and AVIF animated export formats ([b90d915](https://github.com/bingling-sama/eidolon/commit/b90d91517a30b2323db624f7efb669a6ef2ae3ed))
- *(examples)* Add resident HTTP rendering server ([cdc45b1](https://github.com/bingling-sama/eidolon/commit/cdc45b132cac99e174eb41b4b244077a4060b0e2))
- *(server)* Implement SkinRenderMC /url/image/both endpoint ([854e93a](https://github.com/bingling-sama/eidolon/commit/854e93a5255725bf0cb31aa19bee1109395e436b))
- Upgrade wgpu to 30 and vite to 8 ([78ecc8c](https://github.com/bingling-sama/eidolon/commit/78ecc8cd15d03e416ec0d9f052bf8d670145147d))
- *(server)* Add Dockerfile and compose setup ([44b40f4](https://github.com/bingling-sama/eidolon/commit/44b40f48cb574c4c23ef9f63f73e0ee2fe9ac4e9))
- *(wasm)* Add WebGL2 fallback support alongside WebGPU ([6bf7b4e](https://github.com/bingling-sama/eidolon/commit/6bf7b4eb1997ab9a519cedbfaba3f0350b9ae9d9))
- *(wasm)* Add webgl2 dual-backend benchmarks and fix buffer readback ([b343772](https://github.com/bingling-sama/eidolon/commit/b343772d0261dcab70ac21638acb0e1f5bf68bd3))
- *(cli)* Add a transparent preview background ([4905ac3](https://github.com/bingling-sama/eidolon/commit/4905ac3aa0c048b47294bf8a30e9df6f6e843c8a))

### Miscellaneous Tasks

- Ignore macOS metadata and dotfiles ([de9dc75](https://github.com/bingling-sama/eidolon/commit/de9dc7539684155a9d4b47bbbdac7044b2ec4bfc))
- Update open source license to MIT ([4157da2](https://github.com/bingling-sama/eidolon/commit/4157da20b6c2afc6ce167b80554a81eb56494c3f))
- *(wasm)* Add rust-analyzer configuration for wasm32 target ([b4599bd](https://github.com/bingling-sama/eidolon/commit/b4599bd9b2059eae02319446ed9ff3e821acf692))

### Performance

- *(wasm)* Optimize image encoding and fix wasm-pack output path ([6335202](https://github.com/bingling-sama/eidolon/commit/633520258c0a51fa08430081760275aa28a89cae))
- *(core)* Optimize GPU readback image buffer copy with fast-path ([72df948](https://github.com/bingling-sama/eidolon/commit/72df948e047a1a5a12467a96936054d436a7ed6e))
- *(core)* Pool offscreen render targets and staging buffers ([f621802](https://github.com/bingling-sama/eidolon/commit/f6218020117ea6e7065a426d8e01d511bbe41982))
- *(core)* Expand and isolate rendering and asset benchmark suites ([b6a019c](https://github.com/bingling-sama/eidolon/commit/b6a019ceb21e11695e259be97b56c7354c0ed317))

### Refactor

- Update default posture values and integrate into CLI arguments ([80ec76c](https://github.com/bingling-sama/eidolon/commit/80ec76cb50d8d978107c3fbf720a33fa990e4c8d))
- *(core)* Decouple asset loading and enable Send+Sync ([302e73e](https://github.com/bingling-sama/eidolon/commit/302e73ebb334ccee3d7bae821b742b27c55be9fb))
- *(assets)* Collapse skin conversion into RawSkin ([5414331](https://github.com/bingling-sama/eidolon/commit/5414331ee53db0270543d2d926af3bfa6008b38a))
- *(model)* Consolidate equipment and body mesh generation ([3713f56](https://github.com/bingling-sama/eidolon/commit/3713f56e166cce953a818660c8e1275d500a5ed2))
- *(core)* Extract rendering engine into crates/core ([42427e8](https://github.com/bingling-sama/eidolon/commit/42427e8804cedfe3c02964758e40788f75e04267))
- *(cli)* Extract CLI application into crates/cli ([02f8c95](https://github.com/bingling-sama/eidolon/commit/02f8c959cf7ede27449531d7a01045e6cf5c48b0))
- *(wasm)* Extract WASM bindings and npm package into crates/wasm ([80b75e4](https://github.com/bingling-sama/eidolon/commit/80b75e447725e833759def1185c27e69632f8b20))
- *(workspace)* Configure monorepo tooling, examples and architecture docs ([c51bc87](https://github.com/bingling-sama/eidolon/commit/c51bc87f398783f93da394d439a0205c9717b0ba))
- *(cli)* Break down main.rs into modular subcomponents ([6e66e5e](https://github.com/bingling-sama/eidolon/commit/6e66e5eac305475a8b57bbd3366ac7453b625d22))
- *(wasm)* Break down wasm lib.rs into modular subcomponents ([7574ddd](https://github.com/bingling-sama/eidolon/commit/7574ddd58ccf01d7c1784a96bc02637b642dd3d2))
- *(core)* Support thread-safe concurrent rendering ([45f64e2](https://github.com/bingling-sama/eidolon/commit/45f64e243c9976420369d3ac4fb3ce9485575d4f))

### Security

- Remove .env from tracking, add to .gitignore, create .env.example ([4f9a8b2](https://github.com/bingling-sama/eidolon/commit/4f9a8b22f7d9477df35e121721b6c383822d2268))

### Testing

- *(core)* Resolve resources/ from the manifest directory ([0e36ff2](https://github.com/bingling-sama/eidolon/commit/0e36ff2de5ab2c3ae56ae6012df21ff1d80d2a62))
- *(core)* Reuse the shared resource helper ([62c5163](https://github.com/bingling-sama/eidolon/commit/62c516311cac048a36d1dfa5475df0336acf85cc))

### Build

- Centralize workspace dependencies and update packages ([77c3f6b](https://github.com/bingling-sama/eidolon/commit/77c3f6b43f25c3501a514227c19cac0c82d5f037))

### Security

- Replace panicking unwrap()/expect() with proper error propagation ([7b1701c](https://github.com/bingling-sama/eidolon/commit/7b1701cb2213042f68a7cbdd7ba8e9a1be92f79c))

## [0.0.2-alpha] - 2026-03-24

### Refactor

- Rewrite with wgpu, replacing opengl ([23dde28](https://github.com/bingling-sama/eidolon/commit/23dde28d102e11e63291e6130cf10931ff666b6e))
- Refactor renderer module into parts, enhance code readability ([c2df82a](https://github.com/bingling-sama/eidolon/commit/c2df82ab50f6d850e20208ae4d2259316fec45f8))
- Optimize depth texture management in Renderer ([7855c91](https://github.com/bingling-sama/eidolon/commit/7855c9197c47c1cff76b6b04ff2486fe3b7edcca))

## [0.0.1-alpha] - 2025-08-24

### Docs

- Add acknowledgements to README ([d35e7bd](https://github.com/bingling-sama/eidolon/commit/d35e7bd62364fd06fce9ed165c9305e1c3e7493c))

### Features

- Restruct renderer code ([e5e2d54](https://github.com/bingling-sama/eidolon/commit/e5e2d54a0ffde3363371df8a2917b01374ddfe08))
- Implement orbital camera controls ([b52e9ca](https://github.com/bingling-sama/eidolon/commit/b52e9ca21eece7a67b215a26c13970c8eb0ba886))
- Refactor model for animation and add walking cycle ([3698c39](https://github.com/bingling-sama/eidolon/commit/3698c39039f19155edd1b24a4456313057c98757))
- Add benchmarking with criterion ([fc40b78](https://github.com/bingling-sama/eidolon/commit/fc40b78514f0ae837784eec036b82572b9d6beed))

### Fix

- Resolve Z-fighting on character model ([4e03ce7](https://github.com/bingling-sama/eidolon/commit/4e03ce7904bde2614d1fcf2b710994988661c9c9))

### Refactor

- Decompose renderer into smaller components ([3456f0c](https://github.com/bingling-sama/eidolon/commit/3456f0ca14730226387923d2d7bf90b75c956cc9))
- Rename project to eidolon ([68a018b](https://github.com/bingling-sama/eidolon/commit/68a018b704796e4bc51c56acc18f9a43a22207c1))

<!-- generated by git-cliff -->
