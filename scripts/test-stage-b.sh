#!/usr/bin/env bash
# Stage B regression: server unit/integration tests, two-host end-to-end on the
# durable file store, and the same flow on a disposable local PostgreSQL.
set -euo pipefail

cd "$(dirname "$0")/.."

cargo build -p oxicord-server -p oxicord-native-host
cargo test -p oxicord-server --test http
cargo test -p oxicord-e2e --test stage_b two_native_hosts -- --nocapture

if ! command -v podman >/dev/null 2>&1; then
  echo "podman is unavailable; PostgreSQL integration was not run" >&2
  exit 0
fi
if ! podman image exists docker.io/library/postgres:16-alpine; then
  echo "postgres:16-alpine is not present locally; PostgreSQL integration was not run" >&2
  exit 0
fi

name="oxicord-pg-e2e-$$"
port="${OXICORD_PG_PORT:-55433}"
cleanup() { podman rm -f "$name" >/dev/null 2>&1 || true; }
trap cleanup EXIT

podman run -d --rm --name "$name" \
  -e POSTGRES_PASSWORD=oxicord -e POSTGRES_USER=oxicord -e POSTGRES_DB=oxicord \
  -p "127.0.0.1:${port}:5432" docker.io/library/postgres:16-alpine >/dev/null

for _ in $(seq 1 40); do
  if podman exec "$name" pg_isready -U oxicord >/dev/null 2>&1; then
    break
  fi
  sleep 0.25
done

export OXICORD_TEST_DATABASE_URL="postgres://oxicord:oxicord@127.0.0.1:${port}/oxicord"
cargo test -p oxicord-server --test http postgres_store -- --nocapture
cargo test -p oxicord-e2e --test stage_b postgres_backend -- --nocapture
