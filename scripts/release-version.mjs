import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const PRE_TAGS = ["alpha", "beta", "rc"];
const BUMP_TAGS = ["major", "minor", "patch"];
const NUM = "(0|[1-9][0-9]*)";
const IDS = "[0-9A-Za-z-]+(?:\\.[0-9A-Za-z-]+)*";
const SEMVER_RE = new RegExp(`^${NUM}\\.${NUM}\\.${NUM}(?:-(${IDS}))?(?:\\+${IDS})?$`);

function parseSemVer(version) {
  if (typeof version !== "string") return null;
  const match = SEMVER_RE.exec(version);
  // Only numeric prerelease identifiers forbid leading zeroes. Build metadata may contain them.
  if (match?.[4]?.split(".").some((id) => /^0[0-9]+$/.test(id))) return null;
  return match;
}

// Locate the exact key in this table, never rust-version or a later dependency.
function findWorkspaceVersion(cargoToml) {
  let inPackage = false;
  for (const line of cargoToml.matchAll(/^.+$/gm)) {
    const text = line[0].trim();
    if (text.startsWith("[")) {
      inPackage = /^\[workspace\.package\]\s*(?:#.*)?$/.test(text);
    } else if (inPackage) {
      const match = /^(\s*version\s*=\s*")([^"]+)"\s*(?:#.*)?$/.exec(line[0]);
      if (match) return { start: line.index + match[1].length, version: match[2] };
    }
  }
  throw new Error("[workspace.package] version not found in Cargo.toml");
}

export function readWorkspaceVersion(cargoToml) {
  return findWorkspaceVersion(cargoToml).version;
}

export function replaceWorkspaceVersion(cargoToml, next) {
  const { start, version } = findWorkspaceVersion(cargoToml);
  if (!parseSemVer(next)) throw new Error("invalid replacement version");
  return cargoToml.slice(0, start) + next + cargoToml.slice(start + version.length);
}

function incBase(major, minor, patch, bump) {
  if (bump === "major") return [BigInt(major) + 1n, 0, 0];
  if (bump === "minor") return [major, BigInt(minor) + 1n, 0];
  return [major, minor, BigInt(patch) + 1n];
}

export function deriveNextVersion(current, arg1, pre) {
  if (pre !== undefined && !PRE_TAGS.includes(pre)) {
    throw new Error(`--pre must be one of alpha|beta|rc, got '${pre}'`);
  }

  if (!BUMP_TAGS.includes(arg1)) {
    const version = typeof arg1 === "string" ? arg1.replace(/^v/, "") : arg1;
    if (!parseSemVer(version)) {
      throw new Error(`expected patch|minor|major or an explicit version, got '${arg1}'`);
    }
    if (pre !== undefined) {
      throw new Error(`--pre cannot be combined with an explicit version '${version}'`);
    }
    return version;
  }

  const match = parseSemVer(current);
  if (!match) {
    throw new Error(`cannot parse current version '${current}'`);
  }
  const [, major, minor, patch, prerelease] = match;

  if (prerelease && arg1 === "patch") {
    const base = `${major}.${minor}.${patch}`;
    if (pre === undefined) return base;

    // Keep the base only for managed prereleases (tag or tag.N).
    const [, tag, counter] = /^([a-z]+)(?:\.(\d+))?$/.exec(prerelease) ?? [];
    if (PRE_TAGS.includes(tag)) {
      const next = tag === pre ? BigInt(counter ?? 0) + 1n : 0;
      return `${base}-${pre}.${next}`;
    }
  }

  const base = incBase(major, minor, patch, arg1).join(".");
  return pre === undefined ? base : `${base}-${pre}.0`;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    const [, , arg1 = "", pre, extra] = process.argv;
    if (extra !== undefined) throw new Error(`unexpected argument '${extra}'`);
    const cargo = readFileSync("Cargo.toml", "utf8");
    const current = readWorkspaceVersion(cargo);
    console.log(deriveNextVersion(current, arg1, pre));
  } catch (err) {
    console.error(`Error: ${err.message}`);
    process.exit(1);
  }
}
