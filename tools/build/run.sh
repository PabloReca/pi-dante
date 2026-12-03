#!/bin/sh
# Run a command in the build container with the repository at /src. Caches (registry, target)
# live in named volumes, so builds stay incremental and nothing is written to the repo's target/.
#   tools/build/run.sh 'cargo build --workspace --locked'
set -e
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
exec podman run --rm --platform linux/arm64 \
    -v "$ROOT":/src -v pi-dante-cargo:/root/.cargo/registry -v pi-dante-target:/src/target \
    ${PODMAN_ARGS:-} pi-dante-build bash -c "$1"
