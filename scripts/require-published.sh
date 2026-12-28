#!/usr/bin/env bash
set -euo pipefail

# The release gate: fail unless every enabled publish job of the Release workflow succeeded and
# reported published=true. The result alone is not enough, because a job is also green when it
# published nothing.
#
# Environment: INPUTS and NEEDS, the `inputs` and `needs` contexts of the workflow as JSON.

FAILED=0
for target in npm crates; do
  state="$(jq -nr --arg target "$target" '
    (env.INPUTS | fromjson)["release_" + $target] as $enabled
    | (env.NEEDS | fromjson)["publish-" + $target] as $job
    | if $enabled == false then "disabled"
      elif $job.result == "success" and $job.outputs.published == "true" then "published"
      else "NOT PUBLISHED (result: \($job.result), published: \($job.outputs.published))"
      end
  ')"
  echo "$target: $state"
  case "$state" in
  disabled | published) ;;
  *) FAILED=1 ;;
  esac
done

if [ "$FAILED" -ne 0 ]; then
  echo "Error: an enabled publish is not confirmed; no tag or GitHub Release is created"
  exit 1
fi
