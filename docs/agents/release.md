# Release Process

Releases are prepared locally and published by CI. Always follow the flow below; do not tag an existing commit and push it directly — the `Release` workflow creates the `v<version>` tag only after all enabled publishes succeed.

## Preparation

```bash
pnpm release patch|minor|major [--pre alpha|beta|rc]
```

`scripts/release.sh` (wired as `package.json#scripts.release`) performs, in order:

1. Derives the next version from `[workspace.package] version` in `Cargo.toml` (Rspack-style rules, table below). An explicit SemVer argument (e.g. `pnpm release 0.2.0`) is still accepted for backward compatibility.
2. Checks the working tree is clean and you are on `main` (release branches are cut from `main`).
3. Creates the branch `release/v<version>`; rejects if the tag `v<version>` or the branch already exists.
4. Bumps the version in:
   - `Cargo.toml` — `[workspace.package] version` and the `eidolon-core` dependency version;
   - `crates/wasm/package.json`.
   - (`crates/core`, `crates/cli`, `crates/wasm` inherit via `version.workspace = true`; `examples/*` stay pinned at `0.0.0`.)
5. Syncs `Cargo.lock` (via `cargo check`).
6. Regenerates `CHANGELOG.md` with git-cliff (`git-cliff --tag v<version> --output CHANGELOG.md`).
7. Commits everything as `chore(release): v<version>` on the release branch. **It does not create a tag.**

### Version derivation rules

| Current version | Command                          | Result                                      |
| --------------- | -------------------------------- | ------------------------------------------- |
| `0.0.5`         | `pnpm release patch`             | `0.0.6`                                     |
| `0.0.5-alpha.4` | `pnpm release patch`             | `0.0.5` (promotes the prerelease to stable) |
| `0.0.5-alpha.4` | `pnpm release minor`             | `0.1.0`                                     |
| `0.0.5`         | `pnpm release patch --pre alpha` | `0.0.6-alpha.0`                             |
| `0.0.5-alpha.4` | `pnpm release patch --pre alpha` | `0.0.5-alpha.5`                             |
| `0.0.5-alpha.4` | `pnpm release patch --pre beta`  | `0.0.5-beta.0`                              |
| `0.0.5-alpha.4` | `pnpm release minor --pre alpha` | `0.1.0-alpha.0`                             |
| `0.0.5-alpha.4` | `pnpm release major --pre rc`    | `1.0.0-rc.0`                                |

`--pre` cannot be combined with an explicit SemVer argument.

## Publishing

1. Push the branch and open a PR:
   ```bash
   git push -u origin release/v<version>
   gh pr create --base main --head release/v<version> --title "chore: release v<version>"
   ```
2. After review, trigger the `Release` workflow **on the release branch** (rehearsal first, then the real release):
   ```bash
   gh workflow run release.yml --ref release/v<version> -f npm_tag=auto -f npm_tag_confirm=auto -f dry_run=true
   gh workflow run release.yml --ref release/v<version> -f npm_tag=auto -f npm_tag_confirm=auto
   ```
3. Merge the release PR back to `main`.

## What the workflow does

`Release` is `workflow_dispatch`-only (no tag trigger). Inputs:

- `npm_tag` (`auto`/`latest`/`alpha`/`beta`/`rc`, default `auto`): npm dist-tag for `@eidolonmc/wasm`. `auto` derives the tag from the version (`-alpha` → `alpha`, `-beta` → `beta`, `-rc` → `rc`, else `latest`). Must match `npm_tag_confirm`.
- `dry_run`: `validate` + `build-cli` only — skips publishing, tagging and the GitHub Release. Use it as a rehearsal.
- `release_npm` / `release_crates`: whether to publish `@eidolonmc/wasm` to npm / `eidolon-core` and `eidolon-cli` to crates.io. Disable both to produce a CLI-binaries-only GitHub Release.

Jobs: `validate-inputs` → `validate` (workspace tests) → `build-cli` (4 targets) → `publish-npm` / `publish-crates` → `github-release`.

The `github-release` job starts once `validate` and `build-cli` succeeded (and never in `dry_run`). Its first step, `scripts/require-published.sh`, stops it unless every **enabled** publish is confirmed: the publish job must succeed **and** report the output `published=true`. A publish job reports it only after uploading; it fails without crates.io credentials (OIDC returned no token and the `CARGO_REGISTRY_TOKEN` secret is empty), and when npm already has the version. After the gate, the job generates the GitHub Release body with git-cliff `--latest` (only commits since the previous tag — never the historical changelog) **before** tagging, then creates and pushes the annotated tag `v<version>`, then publishes the GitHub Release. The tag is a product of a successful publish, not its trigger. The workflow does **not** write `CHANGELOG.md` back to the repo; the changelog is committed by `release.sh`.

## Rules and pitfalls

- **Never tag an existing commit and push it directly.** The tag is created by `github-release` only after the enabled publishes succeed. A manual tag bypasses the version consistency that `release.sh` and the workflow maintain; stale `Cargo.toml` / `crates/wasm/package.json` versions make `publish-crates` fail with `crate ... already exists on crates.io index` and `publish-npm` fail with `nothing was uploaded: npm already has this version`.
- **A green publish job does not prove that anything was published**: a skipped step leaves its job green, and pnpm succeeds without uploading a version that npm already has. Do not put an `if` on a publish step, and report `published=true` only after an upload. `pnpm check:release-gate` tests this by running the gate and the publish scripts with stand-ins for `cargo` and `pnpm`; CI runs it on every PR.
- If a publish fails, no tag or GitHub Release is created. Fix the cause and re-trigger the workflow; on the retry disable the already-succeeded side with `-f release_npm=false` / `-f release_crates=false`, otherwise publishing the same version again fails.
- `release.sh` exits if the tag or the release branch already exists. To redo a local preparation, delete the branch (`git branch -D release/v<version>`) and re-run. Deleting a remote tag (`git push origin :refs/tags/v<version>`) does not remove an already-created GitHub Release or published packages.
- `dry_run` does not publish and does not tag; it is a build/test rehearsal. Nothing it produces is visible outside the run.
- To regenerate the changelog alone (e.g. after a manual fix): `npx --yes git-cliff --tag v<version> --output CHANGELOG.md`.
