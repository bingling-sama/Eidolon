#!/usr/bin/env bash
set -euo pipefail

# Static regression check for the release gate (issue #86).
# A publish step that is skipped leaves its job green, so the tag and the GitHub Release must
# depend on what the publish jobs report, not only on their result. This reads the workflow and
# publishes nothing.
#
# Usage:
#   pnpm check:release-gate
#   bash scripts/check-release-gate.sh [workflow.yml]

WORKFLOW="${1:-$(dirname "$0")/../.github/workflows/release.yml}"
OUTPUT='published: ${{ steps.publish.outputs.published }}'
REPORT='echo "published=true" >> "$GITHUB_OUTPUT"'
FAILED=0

# Print the lines of one job, without comments.
job() {
  awk -v name="  $1:" '
    /^  [^ #]/ { inside = ($0 == name) }
    inside && !/^ *#/
  ' "$WORKFLOW"
}

# Print the lines of the step with `id: publish` from a job on stdin.
publish_step() {
  awk '
    /^      - / { if (found) exit; step = "" }
    { step = step $0 "\n" }
    /^        id: publish$/ { found = 1 }
    END { if (found) printf "%s", step }
  '
}

contains() {
  grep -qF -- "$2" <<<"$1"
}

# The step reports published=true, and does so in its last line, after every publish.
reports_last() {
  [ "$(sed 's/^ *//' <<<"$1" | grep -v '^$' | tail -n 1)" = "$REPORT" ]
}

# check <description> <command...>: run the command and record whether it succeeded.
check() {
  if "${@:2}"; then
    echo "ok: $1"
  else
    echo "FAILED: $1"
    FAILED=1
  fi
}

no_skip_condition() {
  [ -n "$CRATES_STEP" ] && ! grep -qE '^(        |      - )if:' <<<"$CRATES_STEP"
}

fails_without_token() {
  # The token check, up to its exit, has to come before the first publish.
  local before="${CRATES_STEP%%cargo publish*}"
  contains "$before" 'if [ -z "$CARGO_REGISTRY_TOKEN" ]; then' && contains "$before" 'exit 1'
}

crates_report() {
  contains "$CRATES_JOB" "$OUTPUT" && reports_last "$CRATES_STEP" &&
    contains "$CRATES_STEP" 'cargo publish -p eidolon-core' &&
    contains "$CRATES_STEP" 'cargo publish -p eidolon-cli'
}

npm_report() {
  contains "$NPM_JOB" "$OUTPUT" && reports_last "$NPM_STEP" &&
    contains "$NPM_STEP" '@eidolonmc/wasm publish'
}

# The gate accepts a disabled publish, or one whose job succeeded and reported published=true.
gate_requires() {
  contains "$GATE_IF" "(inputs.release_$1 == false || (needs.publish-$1.result == 'success' && needs.publish-$1.outputs.published == 'true')) &&"
}

dry_run_guards() {
  local condition
  for condition in "$CRATES_IF" "$NPM_IF" "$GATE_IF"; do
    contains "$condition" '&& !inputs.dry_run }}' || return 1
  done
}

# Print the `if` of a job on stdin.
job_condition() {
  grep -m1 '^    if:' || true
}

CRATES_JOB="$(job publish-crates)"
NPM_JOB="$(job publish-npm)"
CRATES_STEP="$(publish_step <<<"$CRATES_JOB")"
NPM_STEP="$(publish_step <<<"$NPM_JOB")"
CRATES_IF="$(job_condition <<<"$CRATES_JOB")"
NPM_IF="$(job_condition <<<"$NPM_JOB")"
GATE_IF="$(job github-release | job_condition)"

check "the crates.io publish step cannot be skipped" no_skip_condition
check "missing crates.io credentials fail the publish step" fails_without_token
check "publish-crates reports published=true after both crates" crates_report
check "the release gate requires the crates.io result and output" gate_requires crates
check "dry_run neither publishes nor releases" dry_run_guards
check "publish-npm reports published=true after publishing" npm_report
check "the release gate requires the npm result and output" gate_requires npm

if [ "$FAILED" -ne 0 ]; then
  echo "The release gate in $WORKFLOW is broken; see docs/agents/release.md"
  exit 1
fi
