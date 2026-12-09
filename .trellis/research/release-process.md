# Release process（发版流程改造定稿）

> 状态：**已确认并落地**（2026-12-10）。发版流程从「手动指定版本号 + 本地打 tag + push 触发 CI」改为 Rspack 式「版本号推导 + release 分支 + 手动触发 CI + 发布成功后由 CI 打 tag」。流程文档见 `docs/agents/release.md`。

## 已确认决策

- 版本号由 `scripts/release.sh` 从 `Cargo.toml` 的 `[workspace.package] version` 推导，命令形态 `pnpm release patch|minor|major [--pre alpha|beta|rc]`；显式 SemVer（如 `pnpm release 0.2.0`）仍可用。
- 推导规则：同 pre 递增（`0.0.5-alpha.4` + `--pre alpha` → `0.0.5-alpha.5`）；换 pre 归零（`--pre beta` → `0.0.5-beta.0`）；`patch` 不带 `--pre` 时把 prerelease 提升为 stable（`0.0.5-alpha.4` + `patch` → `0.0.5`）；minor/major 丢弃 pre。
- `release.sh` 在 `release/v<version>` 分支上提交 `chore(release): v<version>`，**本地不再打 tag**。
- `Release` workflow 改为 `workflow_dispatch`：输入 `npm_tag`(+`npm_tag_confirm`)、`dry_run`、`release_npm`/`release_crates`；**只有所有启用的 publish 成功后才打 tag 并建 GitHub Release**（tag 是发布成功的产物而非触发器）。
- npm dist-tag 默认 `auto`：按版本自动推导 `alpha`/`beta`/`rc`/`latest`（行为变化：alpha 版本不再发到 `latest`，可用 `-f npm_tag=latest` 覆盖）。

## 明确不搬（Rspack 方案中被排除的部分）

- npm↔crate 版本映射公式 + 运行时校验：仅在两生态版本号必须分叉时才有意义；当前两边同版本（0.x），保持同步即可。
- cargo-workspaces / `--exact` pin：3 个 crate 靠 `version.workspace = true` 继承，正则替换足够。
- canary/nightly/debug 渠道：0.x 阶段 alpha 流即 canary，无用户基础。
- Ecosystem CI、14 平台矩阵、自托管 runner、draft release notes：当前体量不需要。

## 依据

调研的知名项目实践（Vite 自研 release 脚本、Rspack `x version` + Release Full、ESLint eslint-release、release-please / release-plz / changelogen 等）结论：对 Eidolon 最贴合的是 Rspack 的「人做决策、脚本做执行、CI 做编排、PR 做 review」四层分工，取其版本推导与 publish-then-tag，弃其体量相关的部分。
