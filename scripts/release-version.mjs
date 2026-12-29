import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const PRE_TAGS = ["alpha", "beta", "rc"];
const BUMP_TAGS = ["major", "minor", "patch"];
const EXPLICIT_SEMVER_RE = /^[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.]+)?$/;
const CURRENT_VERSION_RE = /^(\d+)\.(\d+)\.(\d+)(?:-([A-Za-z0-9]+)(?:\.(\d+))?)?$/;

export function readWorkspaceVersion(cargoToml) {
  const match = cargoToml.match(/\[workspace\.package\][^]*?version\s*=\s*"([^"]+)"/m);
  if (!match) {
    throw new Error("[workspace.package] version not found in Cargo.toml");
  }
  return match[1];
}

function incBase(major, minor, patch, bump) {
  if (bump === "major") return [major + 1, 0, 0];
  if (bump === "minor") return [major, minor + 1, 0];
  return [major, minor, patch + 1];
}

export function deriveNextVersion(current, rawArg1, pre = "none") {
  let arg1 = rawArg1;
  if (arg1.startsWith("v")) arg1 = arg1.slice(1);

  if (pre !== "none" && !PRE_TAGS.includes(pre)) {
    throw new Error(`--pre must be one of alpha|beta|rc, got '${pre}'`);
  }

  // Explicit version: pass through (cannot be combined with --pre).
  if (EXPLICIT_SEMVER_RE.test(arg1)) {
    if (pre !== "none") {
      throw new Error(`--pre cannot be combined with an explicit version '${arg1}'`);
    }
    return arg1;
  }

  if (!BUMP_TAGS.includes(arg1)) {
    throw new Error(`expected patch|minor|major or an explicit version, got '${arg1}'`);
  }

  const match = current.match(CURRENT_VERSION_RE);
  if (!match) {
    throw new Error(`cannot parse current version '${current}'`);
  }
  const [, major, minor, patch, curPre, curPreNum] = match;

  if (pre !== "none") {
    if (curPre && arg1 === "patch" && PRE_TAGS.includes(curPre)) {
      if (curPre === pre) {
        // Same pre tag on a patch bump: keep incrementing the trailing number.
        const num = curPreNum === undefined ? 1 : Number(curPreNum) + 1;
        return `${major}.${minor}.${patch}-${pre}.${num}`;
      }
      // Switching pre tag on a patch bump: reset the counter.
      return `${major}.${minor}.${patch}-${pre}.0`;
    }
    // Bump the base version (stable -> prerelease, or minor/major bump), then attach a fresh pre.
    const [maj, min, pat] = incBase(Number(major), Number(minor), Number(patch), arg1);
    return `${maj}.${min}.${pat}-${pre}.0`;
  }

  if (curPre && arg1 === "patch") {
    // Promote the current prerelease to stable, keeping the base version.
    return `${major}.${minor}.${patch}`;
  }

  // Plain bump; a prerelease is dropped on minor/major bumps.
  const [maj, min, pat] = incBase(Number(major), Number(minor), Number(patch), arg1);
  return `${maj}.${min}.${pat}`;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    const [, , arg1 = "", pre = "none"] = process.argv;
    const cargo = readFileSync("Cargo.toml", "utf8");
    const current = readWorkspaceVersion(cargo);
    console.log(deriveNextVersion(current, arg1, pre));
  } catch (err) {
    console.error(`Error: ${err.message}`);
    process.exit(1);
  }
}
