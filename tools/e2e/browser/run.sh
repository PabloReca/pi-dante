#!/bin/sh
# Build the release binary and run the browser tests against it (crates/web/ui/e2e-real) in
# the browser image. Like tools/build/run.sh: rootful, privileged, caches in named volumes.
set -e
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
exec podman run --rm --platform linux/arm64 --privileged --mac-address 00:16:3e:00:00:05 \
    -v "$ROOT":/src -v pi-dante-cargo:/root/.cargo/registry -v pi-dante-target:/src/target \
    -v pi-dante-browser-modules:/src/crates/web/ui/node_modules \
    pi-dante-browser bash -c '
        set -e
        cargo build --release --locked -p pi-dante --bins
        cd crates/web/ui
        pnpm install --frozen-lockfile --store-dir /root/.pnpm-store
        pnpm build
        PI_DANTE_BIN=/src/target/release pnpm exec playwright test -c playwright.real.config.ts '"${*:-}"
