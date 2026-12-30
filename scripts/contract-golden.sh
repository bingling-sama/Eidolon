#!/usr/bin/env bash
set -euo pipefail

# Cross-entry golden comparison for the shared SceneSpec fixture.
#
# The core-direct golden is enforced in-process by `crates/core/tests/golden.rs`
# (tolerant per-pixel on any GPU; byte-exact via `EIDOLON_EXACT_GOLDEN=1` on the
# pinned Lavapipe CI job). This script documents how the CLI and server entry
# points render the *same* fixture and are `cmp`'d byte-for-byte against the
# committed reference. It is meant to run on the host or in CI, where a GPU and a
# running server are available; it is not wired into `cargo test` because pulling
# two binaries into a core unit test is not viable.
#
# Reference and fixture (repository root):
#   tests/contract/scene-specs/golden.json            the shared SceneSpec
#   crates/core/tests/snapshots/contract/golden.snap.png  the committed RGBA reference
#
# Each entry point resolves the fixture's `texture` reference (`bingling_sama.png`)
# with its own `TextureResolver`/path rule, so the host must make that reference
# resolve to `resources/bingling_sama.png` (e.g. copy the skin next to the config,
# or point the server resolver at the repo `resources/` directory).

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FIXTURE="$ROOT/tests/contract/scene-specs/golden.json"
REFERENCE="$ROOT/crates/core/tests/snapshots/contract/golden.snap.png"

command -v cmp >/dev/null || {
  echo "error: cmp not found" >&2; exit 1
}

# 1) CLI: `eidolon render --scene-config <fixture>`. The texture ref resolves
#    relative to the config file's directory, so stage the skin beside it first.
CLI_WORK="$(mktemp -d)"
cp "$FIXTURE" "$CLI_WORK/golden.json"
cp "$ROOT/resources/bingling_sama.png" "$CLI_WORK/bingling_sama.png"
cargo run -q -p eidolon-cli -- render \
  --scene-config "$CLI_WORK/golden.json" \
  -o "$CLI_WORK/golden-cli.png"
# Keep `cmp` its own command: as the left side of `&&` its failure would not stop
# the script under `set -e`, so a mismatching CLI render could still exit 0.
if ! cmp "$CLI_WORK/golden-cli.png" "$REFERENCE"; then
  echo "error: CLI render differs from the committed reference" >&2
  exit 1
fi
echo "cli: pixel-identical"

# 2) Server: `POST /scene/render` with the fixture body. Start it against the
#    repo `resources/` directory so the texture ref resolves to the bundled skin.
SERVER_WORK="$(mktemp -d)"
cargo run -q -p eidolon-server -- \
  --port 8787 \
  --texture-dir "$ROOT/resources" \
  >"$SERVER_WORK/server.log" 2>&1 &
SERVER_PID=$!
trap 'kill "$SERVER_PID" 2>/dev/null || true' EXIT

# Wait for the server to come up, then POST the fixture and `cmp` the PNG body.
BASE_URL="${EIDOLON_SERVER_URL:-http://127.0.0.1:8787}"
for _ in $(seq 1 50); do
  if curl -fsS "$BASE_URL/health" >/dev/null 2>&1; then break; fi
  sleep 0.2
done
if ! curl -fsS "$BASE_URL/health" >/dev/null 2>&1; then
  echo "error: server did not become healthy; server log follows" >&2
  cat "$SERVER_WORK/server.log" >&2
  exit 1
fi
curl -fsS -X POST "$BASE_URL/scene/render" \
  -H 'content-type: application/json' \
  --data-binary "@$FIXTURE" \
  -o "$SERVER_WORK/golden-server.png"
if ! cmp "$SERVER_WORK/golden-server.png" "$REFERENCE"; then
  echo "error: server render differs from the committed reference" >&2
  exit 1
fi
echo "server: pixel-identical"
