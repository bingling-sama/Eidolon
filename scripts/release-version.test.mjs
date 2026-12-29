// Regression tests for release version derivation and release.sh argument handling.
//
// Usage: pnpm check:release-version

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { deriveNextVersion, readWorkspaceVersion } from "./release-version.mjs";

const root = fileURLToPath(new URL("..", import.meta.url));
const releaseScript = join(root, "scripts/release.sh");

function runReleaseSh(args, currentVersion = "0.0.6-alpha.0") {
  const dir = mkdtempSync(join(tmpdir(), "release-version-"));
  try {
    writeFileSync(
      join(dir, "Cargo.toml"),
      `[workspace.package]\nversion = "${currentVersion}"\n`,
    );
    // Stub git so release.sh stops cleanly at the branch check after deriving VERSION.
    writeFileSync(
      join(dir, "git"),
      `#!/usr/bin/env bash
case "$1" in
  status) exit 0 ;;
  rev-parse) echo "not-main"; exit 0 ;;
  *) exit 1 ;;
esac
`,
    );
    chmodSync(join(dir, "git"), 0o755);

    const { status, stdout, stderr } = spawnSync("bash", [releaseScript, ...args], {
      cwd: dir,
      encoding: "utf8",
      env: {
        ...process.env,
        PATH: dir + delimiter + process.env.PATH,
      },
    });
    return { status, stdout, stderr, output: stdout + stderr };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("derives next version from a stable workspace version", () => {
  assert.equal(deriveNextVersion("0.0.5", "patch"), "0.0.6");
  assert.equal(deriveNextVersion("0.0.5", "minor"), "0.1.0");
  assert.equal(deriveNextVersion("0.0.5", "major"), "1.0.0");
  assert.equal(deriveNextVersion("0.0.5", "patch", "alpha"), "0.0.6-alpha.0");
  assert.equal(deriveNextVersion("0.0.5", "minor", "beta"), "0.1.0-beta.0");
  assert.equal(deriveNextVersion("0.0.5", "major", "rc"), "1.0.0-rc.0");
});

test("derives next version from a prerelease workspace version", () => {
  // Patch stays on the current base version (promotes, increments, or switches pre tag).
  assert.equal(deriveNextVersion("0.0.5-alpha.4", "patch"), "0.0.5");
  assert.equal(deriveNextVersion("0.0.5-alpha.4", "patch", "alpha"), "0.0.5-alpha.5");
  assert.equal(deriveNextVersion("0.0.5-alpha.4", "patch", "beta"), "0.0.5-beta.0");
  assert.equal(deriveNextVersion("0.0.5-alpha.4", "patch", "rc"), "0.0.5-rc.0");
  assert.equal(deriveNextVersion("0.0.5-alpha", "patch", "alpha"), "0.0.5-alpha.1");

  // Minor and major always bump the base version, with or without --pre.
  assert.equal(deriveNextVersion("0.0.5-alpha.4", "minor"), "0.1.0");
  assert.equal(deriveNextVersion("0.0.5-alpha.4", "major"), "1.0.0");
  assert.equal(deriveNextVersion("0.0.5-alpha.4", "minor", "alpha"), "0.1.0-alpha.0");
  assert.equal(deriveNextVersion("0.0.5-alpha.4", "minor", "beta"), "0.1.0-beta.0");
  assert.equal(deriveNextVersion("0.0.5-alpha.4", "major", "alpha"), "1.0.0-alpha.0");
  assert.equal(deriveNextVersion("0.0.5-alpha.4", "major", "rc"), "1.0.0-rc.0");
  assert.equal(deriveNextVersion("0.0.6-alpha.0", "minor", "alpha"), "0.1.0-alpha.0");
});

test("passes through explicit SemVer and rejects combining it with --pre", () => {
  assert.equal(deriveNextVersion("0.0.6-alpha.0", "0.2.0"), "0.2.0");
  assert.equal(deriveNextVersion("0.0.6-alpha.0", "v0.2.0"), "0.2.0");
  assert.equal(deriveNextVersion("0.0.6-alpha.0", "1.0.0-rc.1"), "1.0.0-rc.1");
  assert.throws(
    () => deriveNextVersion("0.0.6-alpha.0", "0.2.0", "alpha"),
    /--pre cannot be combined with an explicit version/,
  );
  assert.throws(
    () => deriveNextVersion("0.0.6-alpha.0", "v0.2.0", "beta"),
    /--pre cannot be combined with an explicit version/,
  );
});

test("rejects invalid bump, pre tag, or workspace version", () => {
  assert.throws(
    () => deriveNextVersion("0.0.6", "bogus"),
    /expected patch\|minor\|major or an explicit version/,
  );
  assert.throws(
    () => deriveNextVersion("0.0.6", "patch", "nightly"),
    /--pre must be one of alpha\|beta\|rc/,
  );
  assert.throws(
    () => deriveNextVersion("not-a-version", "patch"),
    /cannot parse current version/,
  );
  assert.throws(
    () => readWorkspaceVersion("[workspace]\nmembers = []\n"),
    /\[workspace\.package\] version not found/,
  );
});

test("release.sh derives minor/major prereleases and validates --pre arguments", () => {
  const minorAlpha = runReleaseSh(["minor", "--pre", "alpha"], "0.0.6-alpha.0");
  assert.match(
    minorAlpha.output,
    /Preparing release v0\.1\.0-alpha\.0 on branch 'release\/v0\.1\.0-alpha\.0'/,
  );

  const majorRc = runReleaseSh(["major", "--pre", "rc"], "0.0.6-alpha.0");
  assert.match(
    majorRc.output,
    /Preparing release v1\.0\.0-rc\.0 on branch 'release\/v1\.0\.0-rc\.0'/,
  );

  const missingPre = runReleaseSh(["patch", "--pre"], "0.0.6-alpha.0");
  assert.notEqual(missingPre.status, 0);
  assert.match(missingPre.output, /--pre requires a value/);
  assert.doesNotMatch(missingPre.output, /unexpected argument '--pre'/);

  const explicitWithPre = runReleaseSh(["0.2.0", "--pre", "alpha"], "0.0.6-alpha.0");
  assert.notEqual(explicitWithPre.status, 0);
  assert.match(explicitWithPre.output, /--pre cannot be combined with an explicit version/);
});
