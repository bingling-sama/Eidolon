// Regression tests for the release gate (issue #86). They read the Release workflow as YAML, run
// its publish scripts with stand-ins for `cargo` and `pnpm`, and publish nothing.
//
// Usage: pnpm check:release-gate
// RELEASE_WORKFLOW selects another workflow file.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";

const root = fileURLToPath(new URL("..", import.meta.url));
const workflow = process.env.RELEASE_WORKFLOW ?? join(root, ".github/workflows/release.yml");
const { jobs } = parse(readFileSync(workflow, "utf8"));
const release = jobs["github-release"];

/** Evaluate a job's `if`. Apart from context names, such an expression is also valid JavaScript. */
function runs(job, contexts) {
  const expression = String(job.if)
    .replace(/^\s*\$\{\{([\s\S]*)\}\}\s*$/, "$1")
    .replace(/\b(?:inputs|needs)(?:\.[\w-]+)+/g, (path) => `context(${JSON.stringify(path)})`);
  const context = (path) => path.split(".").reduce((value, key) => value?.[key], contexts);
  return Boolean(new Function("context", "always", `return ${expression};`)(context, () => true));
}

/** The step whose output a publish job passes on as `published`. */
function publishStep(job) {
  const [, id] = /^\$\{\{\s*steps\.([\w-]+)\.outputs\.published\s*\}\}$/.exec(
    job.outputs?.published ?? "",
  ) ?? [];
  const step = job.steps.find((step) => step.id === id);
  assert.ok(id && step, "the job passes on the `published` output of one of its steps");
  return step;
}

/** Run a shell script the way GitHub Actions does, with `commands` replacing real programs. */
function runScript(script, commands, env = {}) {
  const dir = mkdtempSync(join(tmpdir(), "release-gate-"));
  try {
    for (const [name, body] of Object.entries({ sleep: "exit 0", ...commands })) {
      writeFileSync(join(dir, name), `#!/usr/bin/env bash\n${body}\n`);
      chmodSync(join(dir, name), 0o755);
    }
    writeFileSync(join(dir, "output"), "");
    writeFileSync(join(dir, "script.sh"), script.replace(/\$\{\{.*?\}\}/g, "value"));
    const { status, stdout, stderr } = spawnSync("bash", ["-e", "script.sh"], {
      cwd: dir,
      encoding: "utf8",
      env: {
        ...process.env,
        PATH: dir + delimiter + process.env.PATH,
        GITHUB_OUTPUT: join(dir, "output"),
        ...env,
      },
    });
    return {
      ok: status === 0,
      published: /^published=true$/m.test(readFileSync(join(dir, "output"), "utf8")),
      log: stdout + stderr,
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const confirmed = { result: "success", outputs: { published: "true" } };
const unconfirmed = { result: "success", outputs: {} };
const failed = { result: "failure", outputs: {} };
const skipped = { result: "skipped", outputs: {} };

function gate(inputs, npm, crates) {
  const script = readFileSync(join(root, "scripts/require-published.sh"), "utf8");
  return runScript(
    script,
    {},
    {
      INPUTS: JSON.stringify(inputs),
      NEEDS: JSON.stringify({ "publish-npm": npm, "publish-crates": crates }),
    },
  ).ok;
}

test("the gate only accepts disabled or confirmed publishes", () => {
  const both = { release_npm: true, release_crates: true };
  assert.equal(gate(both, confirmed, confirmed), true);
  for (const other of [unconfirmed, failed, skipped, undefined]) {
    assert.equal(gate(both, confirmed, other), false);
    assert.equal(gate(both, other, confirmed), false);
  }
  assert.equal(gate({ release_npm: true, release_crates: false }, confirmed, skipped), true);
  assert.equal(gate({ release_npm: false, release_crates: true }, skipped, confirmed), true);
  assert.equal(gate({ release_npm: false, release_crates: false }, skipped, skipped), true);
  assert.equal(gate({}, skipped, skipped), false);
});

test("github-release passes the gate before anything else can be tagged or released", () => {
  for (const job of ["publish-npm", "publish-crates"]) assert.ok(release.needs.includes(job));
  const index = release.steps.findIndex((step) => step.run?.includes("require-published.sh"));
  assert.notEqual(index, -1);
  const step = release.steps[index];
  assert.equal(step.if, undefined);
  assert.equal(step["continue-on-error"], undefined);
  assert.match(step.env.INPUTS, /^\$\{\{\s*toJSON\(inputs\)\s*\}\}$/i);
  assert.match(step.env.NEEDS, /^\$\{\{\s*toJSON\(needs\)\s*\}\}$/i);
  for (const before of release.steps.slice(0, index)) {
    assert.match(before.uses ?? "", /^actions\/checkout@/);
  }
  // Without an `if` of their own, later steps do not run after a failed one.
  for (const after of release.steps.slice(index + 1)) assert.equal(after.if, undefined);
});

test("jobs run when enabled and never in a dry run", () => {
  const needs = { validate: { result: "success" }, "build-cli": { result: "success" } };
  const enabled = { release_npm: true, release_crates: true, dry_run: false };
  const targets = { "publish-npm": "release_npm", "publish-crates": "release_crates" };
  for (const [name, input] of Object.entries(targets)) {
    assert.equal(runs(jobs[name], { inputs: enabled, needs }), true);
    assert.equal(runs(jobs[name], { inputs: { ...enabled, [input]: false }, needs }), false);
    assert.equal(runs(jobs[name], { inputs: { ...enabled, dry_run: true }, needs }), false);
  }
  const disabled = { ...enabled, release_npm: false, release_crates: false };
  for (const inputs of [enabled, disabled]) {
    assert.equal(runs(release, { inputs, needs }), true);
    assert.equal(runs(release, { inputs: { ...inputs, dry_run: true }, needs }), false);
    for (const job of Object.keys(needs)) {
      const broken = { ...needs, [job]: { result: "failure" } };
      assert.equal(runs(release, { inputs, needs: broken }), false);
    }
  }
});

test("publish steps are never skipped or allowed to fail", () => {
  for (const job of [jobs["publish-npm"], jobs["publish-crates"]]) {
    const step = publishStep(job);
    assert.equal(job["continue-on-error"], undefined);
    assert.equal(step.if, undefined);
    assert.equal(step["continue-on-error"], undefined);
  }
});

test("publish-crates reports published only after both crates", () => {
  const { run } = publishStep(jobs["publish-crates"]);
  const publish = (cargo, token = "token") =>
    runScript(run, { cargo }, { CARGO_REGISTRY_TOKEN: token });
  const failOn = (crate) => `case "$*" in *"${crate}"*) exit 101 ;; esac`;

  const result = publish(`echo "cargo $*"`);
  assert.deepEqual([result.ok, result.published], [true, true]);
  for (const crate of ["eidolon-core", "eidolon-cli"]) {
    assert.match(result.log, new RegExp(`^cargo publish .*${crate}\\b`, "m"));
    const partial = publish(failOn(crate));
    assert.deepEqual([partial.ok, partial.published], [false, false], crate);
  }

  const withoutToken = publish(`echo "cargo $*"`, "");
  assert.deepEqual([withoutToken.ok, withoutToken.published], [false, false]);
  assert.doesNotMatch(withoutToken.log, /^cargo /m);
});

test("publish-npm reports published only if a new version was uploaded", () => {
  const { run } = publishStep(jobs["publish-npm"]);
  // pnpm succeeds and lists nothing when the registry already has the version.
  const pnpm = (packages) =>
    `case "$*" in *--report-summary*) echo '${
      JSON.stringify({ publishedPackages: packages })
    }' > pnpm-publish-summary.json ;; esac`;

  const uploaded = runScript(run, { pnpm: pnpm([{ name: "@eidolonmc/wasm", version: "1.0.0" }]) });
  assert.deepEqual([uploaded.ok, uploaded.published], [true, true], uploaded.log);
  for (const command of [pnpm([]), "exit 0", "exit 1"]) {
    const { ok, published } = runScript(run, { pnpm: command });
    assert.deepEqual([ok, published], [false, false], command);
  }
});
