#!/usr/bin/env bash
# Stage C regression: MLS unit tests, server authorization, and two real native
# hosts through the local server on both storage backends.
set -euo pipefail

cd "$(dirname "$0")/.."

cargo build -p oxicord-server -p oxicord-native-host
cargo test -p oxicord-mls
cargo test -p oxicord-server --test http
cargo test -p oxicord-e2e --test stage_c encrypted_channels_through_the_file_store

if ! command -v podman >/dev/null 2>&1; then
  echo "podman is unavailable; PostgreSQL Stage C was not run" >&2
  exit 0
fi
if ! podman image exists docker.io/library/postgres:16-alpine; then
  echo "postgres:16-alpine is not present locally; PostgreSQL Stage C was not run" >&2
  exit 0
fi

name="oxicord-pg-stagec-$$"
port="${OXICORD_PG_PORT:-55434}"
cleanup() { podman rm -f "$name" >/dev/null 2>&1 || true; }
trap cleanup EXIT

podman run -d --rm --name "$name" \
  -e POSTGRES_PASSWORD=oxicord -e POSTGRES_USER=oxicord -e POSTGRES_DB=oxicord \
  -p "127.0.0.1:${port}:5432" docker.io/library/postgres:16-alpine >/dev/null
for _ in $(seq 1 40); do
  podman exec "$name" pg_isready -U oxicord >/dev/null 2>&1 && break
  sleep 0.25
done

export OXICORD_TEST_DATABASE_URL="postgres://oxicord:oxicord@127.0.0.1:${port}/oxicord"
cargo test -p oxicord-e2e --test stage_c encrypted_channels_through_postgres
