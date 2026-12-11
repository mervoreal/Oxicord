#!/usr/bin/env bash
# Build a self-contained local Linux package: the gpuix-svelte frontend, the
# matching Rust host and a deterministic offline fixture. No installer and no
# system change.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/dist/oxicord-native-linux-x64"
BUN="${BUN:-$HOME/.bun/bin/bun}"

cd "$ROOT"
cargo build --release --locked -p oxicord-native-host --offline
(cd frontend-native && PATH="$(dirname "$BUN"):$PATH" "$BUN" install --frozen-lockfile >/dev/null && PATH="$(dirname "$BUN"):$PATH" "$BUN" run build)

STAGE="$(mktemp -d "$ROOT/dist/.oxicord-native.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
cp frontend-native/dist/oxicord-native "$STAGE/oxicord-native"
cp target/release/oxicord-native-host "$STAGE/oxicord-native-host"
cp crates/oxicord-native-bridge/examples/demo.jsonl "$STAGE/demo.jsonl"
file "$STAGE/oxicord-native-host" | grep -q 'with debug_info' && { echo "debug host refused" >&2; exit 1; } || true

cat > "$STAGE/run-oxcord.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export OXICORD_BRIDGE=host
export OXICORD_NATIVE_HOST="$DIR/oxicord-native-host"
export OXICORD_NATIVE_SCRIPT="$DIR/demo.jsonl"
export OXICORD_NATIVE_FIXTURE="$DIR/demo.jsonl"
export OXICORD_CONFIG_DIR="$DIR/user-config"
exec "$DIR/oxicord-native" "$@"
EOF
chmod +x "$STAGE/run-oxcord.sh"

cat > "$STAGE/README.txt" <<'EOF'
Oxicord native offline package
Run ./run-oxcord.sh.
This package uses the deterministic fixture host, not a Discord account.
Live sign-in and external services are disabled.
EOF

{
  echo "commit=$(git -C "$ROOT" rev-parse HEAD)"
  echo "profile=release"
  echo "bun=$("$BUN" --version)"
  (cd "$STAGE" && sha256sum oxicord-native oxicord-native-host demo.jsonl)
} > "$STAGE/BUILD_INFO.txt"

rm -rf "$OUT"
mv "$STAGE" "$OUT"
trap - EXIT
echo "package: $OUT"
ls -lh "$OUT"
