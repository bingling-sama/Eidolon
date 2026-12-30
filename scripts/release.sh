#!/usr/bin/env bash
set -euo pipefail

# Release preparation script for Eidolon.
# Derives the next version from [workspace.package] version in Cargo.toml
# (bump type + optional pre tag, Rspack-style rules), bumps it in
# Cargo.toml / crates/wasm/package.json, regenerates CHANGELOG.md with
# git-cliff, and commits everything on a release/v<version> branch.
#
# Usage:
#   pnpm release <patch|minor|major> [--pre alpha|beta|rc]
#   pnpm release <version>                    # explicit SemVer, e.g. 0.2.0
#
# Examples (current version 0.0.5-alpha.4):
#   pnpm release patch                # 0.0.5   (promote prerelease to stable)
#   pnpm release patch --pre alpha     # 0.0.5-alpha.5
#   pnpm release patch --pre beta      # 0.0.5-beta.0
#   pnpm release minor                 # 0.1.0
#   pnpm release minor --pre alpha     # 0.1.0-alpha.0

usage() {
  echo "Usage: pnpm release <patch|minor|major> [--pre alpha|beta|rc]"
  echo "       pnpm release <version>            (explicit SemVer, e.g. 0.2.0)"
  exit 1
}

if [ $# -eq 0 ]; then
  usage
fi
if [ "$1" = "--pre" ]; then
  echo "Error: --pre requires a bump type (patch|minor|major) before it."
  usage
fi

args=("$1")
shift
if [ "${1:-}" = "--pre" ]; then
  if [[ -z "${2:-}" || "${2:-}" == -* ]]; then
    echo "Error: --pre requires a value (alpha|beta|rc)."
    usage
  fi
  args+=("$2")
  shift 2
fi
if [ $# -gt 0 ]; then
  echo "Error: unexpected argument '$1'."
  usage
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# Derive VERSION. An explicit SemVer (optional 'v' prefix) passes through;
# bump types are derived from the current workspace version in Cargo.toml.
VERSION="$(node "$SCRIPT_DIR/release-version.mjs" "${args[@]}")"

TAG="v$VERSION"
BRANCH="release/v$VERSION"

echo "==> Preparing release $TAG on branch '$BRANCH'..."

# 1. Working tree must be clean and on main (release branches are cut from main).
if [ -n "$(git status --porcelain)" ]; then
  echo "Error: Working directory has uncommitted changes. Please commit or stash first."
  git status --short
  exit 1
fi

CURRENT_BRANCH="$(git rev-parse --abbrev-ref HEAD)"
if [ "$CURRENT_BRANCH" != "main" ]; then
  echo "Error: Release branches are cut from 'main', but you are on '$CURRENT_BRANCH'."
  exit 1
fi

if git rev-parse "$TAG" >/dev/null 2>&1; then
  echo "Error: Git tag '$TAG' already exists."
  exit 1
fi
if git rev-parse --verify "$BRANCH" >/dev/null 2>&1; then
  echo "Error: Branch '$BRANCH' already exists. Delete it first if you want to redo the preparation."
  exit 1
fi

git checkout -b "$BRANCH"

# 2. Check git-cliff availability
if command -v git-cliff >/dev/null 2>&1; then
  CLIFF_CMD="git-cliff"
elif command -v npx >/dev/null 2>&1; then
  CLIFF_CMD="npx --yes git-cliff"
else
  echo "Error: Neither 'git-cliff' nor 'npx' found."
  echo "Please install git-cliff: cargo install git-cliff"
  exit 1
fi

echo "==> Updating version in Cargo.toml and package.json to $VERSION..."

# 3. Update Cargo.toml workspace.package version and crates/wasm/package.json
node --input-type=module -e '
import fs from "node:fs";
import { pathToFileURL } from "node:url";
const { replaceWorkspaceVersion } = await import(pathToFileURL(process.argv[2]));
const version = process.argv[1];

// Update root Cargo.toml [workspace.package] version and eidolon-core dependency version
const cargoPath = "Cargo.toml";
const cargo = fs.readFileSync(cargoPath, "utf8");
let updatedCargo = replaceWorkspaceVersion(cargo, version);
updatedCargo = updatedCargo.replace(
  /(eidolon-core\s*=\s*\{[^}]*version\s*=\s*")[^"]+(")/m,
  `$1${version}$2`
);
if (cargo === updatedCargo) {
  console.error("Warning: Cargo.toml version was not modified (already up to date?)");
}
fs.writeFileSync(cargoPath, updatedCargo);

// Update crates/wasm/package.json
const wasmPkgPath = "crates/wasm/package.json";
if (fs.existsSync(wasmPkgPath)) {
  const pkg = JSON.parse(fs.readFileSync(wasmPkgPath, "utf8"));
  pkg.version = version;
  fs.writeFileSync(wasmPkgPath, JSON.stringify(pkg, null, 2) + "\n");
}
' "$VERSION" "$SCRIPT_DIR/release-version.mjs"

# 4. Sync Cargo.lock
echo "==> Updating Cargo.lock..."
cargo check -p eidolon-cli --quiet >/dev/null 2>&1 || cargo metadata --format-version 1 >/dev/null

# 5. Generate CHANGELOG.md
echo "==> Generating CHANGELOG.md via $CLIFF_CMD..."
$CLIFF_CMD --tag "$TAG" --output CHANGELOG.md

# 6. Commit on the release branch (no local tag; the Release workflow creates
#    the tag only after all enabled publishes succeed).
echo "==> Creating release commit..."
git add Cargo.toml Cargo.lock crates/wasm/package.json CHANGELOG.md
git commit -m "chore(release): $TAG"

echo ""
echo "================================================================"
echo "  Release $TAG prepared on branch '$BRANCH' (no local tag)."
echo "================================================================"
echo ""
echo "Next steps:"
echo ""
echo "  1. Push the branch and open a PR:"
echo "       git push -u origin $BRANCH"
echo "       gh pr create --base main --head $BRANCH --title 'chore: release $TAG'"
echo ""
echo "  2. After review, trigger the Release workflow on the release branch"
echo "     (rehearsal first, then the real release):"
echo "       gh workflow run release.yml --ref $BRANCH -f npm_tag=auto -f npm_tag_confirm=auto -f dry_run=true"
echo "       gh workflow run release.yml --ref $BRANCH -f npm_tag=auto -f npm_tag_confirm=auto"
echo ""
echo "  3. Merge the PR back to main."
echo ""
echo "  The workflow creates tag $TAG only after all enabled publishes succeed."
echo ""
echo "To undo this local preparation:"
echo "  git checkout main"
echo "  git branch -D $BRANCH"
echo ""
