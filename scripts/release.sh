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

usage() {
  echo "Usage: pnpm release <patch|minor|major> [--pre alpha|beta|rc]"
  echo "       pnpm release <version>            (explicit SemVer, e.g. 0.2.0)"
  exit 1
}

if [ $# -eq 0 ]; then
  usage
fi

ARG1="$1"
shift
PRE="none"
if [ "${1:-}" = "--pre" ]; then
  PRE="${2:-none}"
  shift 2 >/dev/null 2>&1 || true
fi
if [ $# -gt 0 ]; then
  echo "Error: unexpected argument '$1'."
  usage
fi

# Derive VERSION. An explicit SemVer (optional 'v' prefix) passes through;
# bump types are derived from the current workspace version in Cargo.toml.
VERSION="$(ARG1="$ARG1" PRE="$PRE" node <<'NODE'
const fs = require("fs");

let arg1 = process.env.ARG1;
const pre = process.env.PRE;

if (arg1.startsWith("v")) arg1 = arg1.slice(1);

const cargo = fs.readFileSync("Cargo.toml", "utf8");
const m = cargo.match(/\[workspace\.package\][^]*?version\s*=\s*\x22([^\x22]+)\x22/m);
if (!m) {
  console.error("Error: [workspace.package] version not found in Cargo.toml");
  process.exit(1);
}
const current = m[1];

// Explicit version: pass through.
if (/^[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.]+)?$/.test(arg1)) {
  console.log(arg1);
  process.exit(0);
}

const preTags = ["alpha", "beta", "rc"];
const bumpTags = ["major", "minor", "patch"];

if (!bumpTags.includes(arg1)) {
  console.error("Error: expected patch|minor|major or an explicit version, got '" + arg1 + "'");
  process.exit(1);
}
if (pre !== "none" && !preTags.includes(pre)) {
  console.error("Error: --pre must be one of alpha|beta|rc, got '" + pre + "'");
  process.exit(1);
}

const cm = current.match(/^(\d+)\.(\d+)\.(\d+)(?:-([A-Za-z0-9]+)(?:\.(\d+))?)?$/);
if (!cm) {
  console.error("Error: cannot parse current version '" + current + "'");
  process.exit(1);
}
const [, major, minor, patch, curPre] = cm;

const incBase = (maj, min, pat, bump) =>
  bump === "major"
    ? [maj + 1, 0, 0]
    : bump === "minor"
      ? [maj, min + 1, 0]
      : [maj, min, pat + 1];

let next;
if (pre !== "none") {
  if (curPre && preTags.includes(curPre)) {
    if (curPre === pre) {
      // Same pre tag: keep incrementing the trailing number.
      const num = cm[5] === undefined ? 1 : Number(cm[5]) + 1;
      next = major + "." + minor + "." + patch + "-" + pre + "." + num;
    } else {
      // Switching pre tag: reset the counter.
      next = major + "." + minor + "." + patch + "-" + pre + ".0";
    }
  } else {
    // Bump the base version, then attach a fresh prerelease.
    const [maj, min, pat] = incBase(Number(major), Number(minor), Number(patch), arg1);
    next = maj + "." + min + "." + pat + "-" + pre + ".0";
  }
} else if (curPre && arg1 === "patch") {
  // Promote the current prerelease to stable, keeping the base version.
  next = major + "." + minor + "." + patch;
} else {
  // Plain bump; a prerelease is dropped on minor/major bumps.
  const [maj, min, pat] = incBase(Number(major), Number(minor), Number(patch), arg1);
  next = maj + "." + min + "." + pat;
}

console.log(next);
NODE
)"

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
node -e '
const fs = require("fs");
const version = process.argv[1];

// Update root Cargo.toml [workspace.package] version and eidolon-core dependency version
const cargoPath = "Cargo.toml";
let cargo = fs.readFileSync(cargoPath, "utf8");
let updatedCargo = cargo.replace(
  /(\[workspace\.package\][^]*?version\s*=\s*")[^"]+(")/m,
  `$1${version}$2`
);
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
' "$VERSION"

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
