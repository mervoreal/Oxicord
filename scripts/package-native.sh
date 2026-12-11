#!/usr/bin/env bash
# Build a self-contained local Linux package: the gpuix-svelte frontend, the
# matching Rust host and a deterministic offline fixture. No installer and no
# system change.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/dist/oxicord-native-linux-x64"
BUN="${BUN:-$HOME/.bun/bin/bun}"

cd "$ROOT"
if [ -z "${HOST_BIN:-}" ]; then
  cargo build --release -p oxicord-native-host --offline
  HOST_BIN="target/release/oxicord-native-host"
fi
(cd frontend-native && PATH="$(dirname "$BUN"):$PATH" "$BUN" run build)

rm -rf "$OUT"
mkdir -p "$OUT"
cp frontend-native/dist/oxicord-native "$OUT/oxicord-native"
cp "$HOST_BIN" "$OUT/oxicord-native-host"
cp crates/oxicord-native-bridge/examples/demo.jsonl "$OUT/demo.jsonl"

cat > "$OUT/run-oxcord.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export OXICORD_BRIDGE=host
export OXICORD_NATIVE_HOST="$DIR/oxicord-native-host"
export OXICORD_NATIVE_SCRIPT="$DIR/demo.jsonl"
export OXICORD_NATIVE_FIXTURE="$DIR/demo.jsonl"
exec "$DIR/oxicord-native" "$@"
EOF
chmod +x "$OUT/run-oxcord.sh"

cat > "$OUT/README.txt" <<'EOF'
Oxicord native offline package
Run ./run-oxcord.sh.
This package uses the deterministic fixture host, not a Discord account.
Live sign-in and external services are disabled.
EOF

echo "package: $OUT"
ls -lh "$OUT"
