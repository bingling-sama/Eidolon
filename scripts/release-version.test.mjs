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
import {
  deriveNextVersion,
  readWorkspaceVersion,
  replaceWorkspaceVersion,
} from "./release-version.mjs";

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
  assert.equal(deriveNextVersion("0.0.5-nightly.4", "patch", "alpha"), "0.0.6-alpha.0");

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
  assert.throws(() => deriveNextVersion("0.0.6"), /expected patch/);
  assert.throws(() => deriveNextVersion("0.0.6", "patch", "none"), /--pre must be/);
  assert.throws(() => deriveNextVersion("0.0.6", "patch", ""), /--pre must be/);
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

test("reads and rewrites only the workspace package version, preserving formatting", () => {
  const cargo = [
    "# [workspace.package]",
    "[package]",
    "version = \"0.0.0\"",
    "[workspace.package] # shared",
    "# version = \"0.1.0\"",
    "rust-version = \"1.80\"",
    "  version=\"1.2.3\" # keep",
    "[workspace.dependencies]",
    "eidolon-core = { version = \"1.2.3\" }",
    "",
  ].join("\r\n");
  const next = "1.2.4-rc.1+build.01";
  assert.equal(readWorkspaceVersion(cargo), "1.2.3");
  const updated = replaceWorkspaceVersion(cargo, next);
  assert.equal(updated, cargo.replace("1.2.3", next));
  assert.equal(readWorkspaceVersion(updated), next);
  assert.throws(() => replaceWorkspaceVersion(cargo, "1.2.4-01"), /invalid replacement/);

  const missing = cargo.replace("  version=\"1.2.3\"", "");
  assert.throws(() => readWorkspaceVersion(missing), /version not found/);
  assert.throws(() => replaceWorkspaceVersion(missing, next), /version not found/);
});

test("release.sh derives minor/major prereleases and validates --pre arguments", () => {
  assert.match(runReleaseSh(["patch"]).output, /Preparing release v0\.0\.6 on branch/);
  const explicit = runReleaseSh(["v1.2.3-rc.1+build.01"]);
  assert.match(explicit.output, /Preparing release v1\.2\.3-rc\.1\+build\.01 on branch/);
  assert.match(explicit.output, /you are on 'not-main'/);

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

test("rejects malformed SemVer in both explicit and workspace versions", () => {
  for (const version of [
    "01.0.0",
    "1.00.0",
    "1.0.01",
    "1.0.0-",
    "1.0.0-.alpha",
    "1.0.0-alpha..1",
    "1.0.0-alpha.",
    "1.0.0-01",
    "1.0.0-rc.01",
    "1.0.0-a_b",
    "1.0.0+",
    "1.0.0+build..1",
    "1.0.0+build+1",
    "1.0.0\n",
  ]) {
    assert.throws(() => deriveNextVersion("1.0.0", version), /explicit version/, version);
    assert.throws(() => deriveNextVersion(version, "patch"), /cannot parse current/, version);
  }
});

test("preserves valid identifiers and drops build metadata on bumps", () => {
  const version = "1.2.3-x-y.01a.0+build.001";
  assert.equal(deriveNextVersion("0.0.0", `v${version}`), version);
  assert.equal(deriveNextVersion(version, "patch"), "1.2.3");
  assert.equal(deriveNextVersion("1.2.3+001", "patch"), "1.2.4");
  assert.equal(deriveNextVersion("1.2.3-rc.9+001", "patch", "rc"), "1.2.3-rc.10");
});

test("increments numeric fields without rounding", () => {
  const n = "9007199254740992";
  assert.equal(deriveNextVersion(`1.0.${n}`, "patch"), "1.0.9007199254740993");
  assert.equal(deriveNextVersion(`1.0.0-rc.${n}`, "patch", "rc"), "1.0.0-rc.9007199254740993");
});

test("the Node CLI rejects surplus positional arguments", () => {
  const result = spawnSync(process.execPath, ["scripts/release-version.mjs", "patch", "rc", "x"], {
    cwd: root,
    encoding: "utf8",
  });
  assert.equal(result.status, 1);
  assert.equal(result.stdout, "");
  assert.match(result.stderr, /unexpected argument 'x'/);
});

test("release.sh rejects bad arguments before preparing a release", () => {
  for (const [args, reason] of [
    [[], /Usage/],
    [[""], /expected/],
    [["vpatch"], /expected/],
    [["v01.0.0"], /expected/],
    [["--pre", "alpha"], /requires a bump type/],
    [["patch", "--unknown"], /unexpected argument/],
    [["patch", "--pre", ""], /requires a value/],
    [["patch", "--pre", "--pre"], /requires a value/],
    [["patch", "--pre", "none"], /--pre must be/],
    [["1.2.3", "--pre", "none"], /--pre must be/],
    [["patch", "--pre", "alpha", "--pre", "rc"], /unexpected argument/],
    [["minor", "extra"], /unexpected argument/],
  ]) {
    const { status, output } = runReleaseSh(args);
    assert.equal(status, 1, output);
    assert.match(output, reason);
    assert.doesNotMatch(output, /Preparing release/);
  }
});
