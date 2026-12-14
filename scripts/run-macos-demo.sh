#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

echo "=== Building DalyShell macOS binaries ==="
cargo build \
  -p daly-core \
  -p daly-ext-demo \
  -p dalyshell-showcase \
  -p daly-settings \
  -p daly-launcher \
  -p daly-keys \
  -p daly-bar

cleanup() {
  echo ""
  echo "Stopping dalyshell-core and daly-ext-demo..."
  kill ${EXT_PID:-} ${CORE_PID:-} 2>/dev/null || true
}
trap cleanup EXIT

echo "=== Starting dalyshell-core + DalyWave reference extension ==="
./target/debug/dalyshell-core >/tmp/dalyshell-core-macos.log 2>&1 &
CORE_PID=$!

for _ in $(seq 1 25); do
  if ./target/debug/dalyshell-ctl ping >/dev/null 2>&1; then
    break
  fi
  sleep 0.2
done

./target/debug/daly-ext-demo >/tmp/dalyshell-ext-macos.log 2>&1 &
EXT_PID=$!
sleep 0.5

echo ""
echo "DalyShell Core + DalyWave demo extension are running!"
echo "Try opening any of these in another terminal while Showcase is open:"
echo "  ./target/debug/daly-settings"
echo "  ./target/debug/daly-launcher"
echo "  ./target/debug/daly-keys"
echo "  ./target/debug/daly-control"
echo "  ./target/debug/daly-bar"
echo ""
echo "Launching dalyshell-showcase (close window to stop)..."
./target/debug/dalyshell-showcase
