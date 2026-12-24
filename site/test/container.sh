#!/bin/sh
# Builds the lab and runs its browser tests inside the build container (Debian bookworm).
# Everything downloaded (Node, npm packages, Chromium, models) is kept under /w/target/site-test, never in the
# repository.
#
#   sh site/test/container.sh [build|test]     (default: test)
set -eu
cache=/w/target/site-test
node_version=v22.24.0
mkdir -p "$cache"

if [ ! -x "$cache/node/bin/node" ]; then
  curl -fsSL "https://nodejs.org/dist/$node_version/node-$node_version-linux-x64.tar.xz" | tar -xJ -C "$cache"
  rm -rf "$cache/node" && mv "$cache/node-$node_version-linux-x64" "$cache/node"
fi
export PATH="$cache/node/bin:$PATH"
export npm_config_cache="$cache/npm-cache"
export npm_config_update_notifier=false
export npm_config_fund=false
export npm_config_audit=false

# The engine package, @fhr-den/symlab-shruti, from this repository: crates/shruti-wasm built for wasm32, then
# wasm-bindgen (the same steps as `npm run build` in npm/shruti, without wasm-pack).
bindgen_version=0.2.130
if [ -z "${SHRUTI_PROBE:-}" ]; then
if [ ! -x "$cache/tools/bin/wasm-bindgen" ] || ! "$cache/tools/bin/wasm-bindgen" --version | grep -q "$bindgen_version"; then
  cargo install --quiet --locked --root "$cache/tools" wasm-bindgen-cli --version "$bindgen_version"
fi
cd /w
export PATH="$PATH:/usr/local/cargo/bin"
if cargo build --quiet --release --target wasm32-unknown-unknown -p shruti-wasm; then
  "$cache/tools/bin/wasm-bindgen" --target web --no-typescript --out-dir npm/shruti/pkg --out-name shruti_wasm \
    target/wasm32-unknown-unknown/release/shruti_wasm.wasm
  (cd npm/shruti && node scripts/after-build.js)
  rm -rf "$cache/engine-pkg" && cp -r npm/shruti/pkg "$cache/engine-pkg"
elif [ -n "${SHRUTI_LAB_LAST_ENGINE:-}" ] && [ -d "$cache/engine-pkg" ]; then
  echo "WARNING: shruti-wasm does not build now; testing with the last engine package that did" >&2
  rm -rf npm/shruti/pkg && cp -r "$cache/engine-pkg" npm/shruti/pkg
else
  exit 1
fi
fi

cd /w/site
if [ -f package-lock.json ]; then npm ci --prefer-offline --no-progress; else npm install --no-progress; fi
npm run build
[ "${1:-test}" = build ] && exit 0

# Chromium and the libraries it needs; apt's downloads are kept between runs.
mkdir -p /usr/local/cargo/registry/apt-archives
echo 'Dir::Cache::Archives "/usr/local/cargo/registry/apt-archives";' > /etc/apt/apt.conf.d/90keep
export PLAYWRIGHT_BROWSERS_PATH="$cache/browsers"
if [ ! -d "$cache/pw/node_modules/playwright" ]; then
  mkdir -p "$cache/pw" && (cd "$cache/pw" && npm init -y >/dev/null && npm install --no-progress playwright@1.66.1)
fi
export NODE_PATH="$cache/pw/node_modules"
"$cache/pw/node_modules/.bin/playwright" install-deps chromium >/dev/null 2>&1
"$cache/pw/node_modules/.bin/playwright" install chromium >/dev/null
export SHRUTI_LAB_CACHE="$cache/fetched"
export SHRUTI_LAB_SHOTS="${SHRUTI_LAB_SHOTS:-/w/target/site-test/shots}"
mkdir -p "$SHRUTI_LAB_CACHE" "$SHRUTI_LAB_SHOTS"
node --test --test-concurrency=1 ${SHRUTI_LAB_TESTS:-test/*.test.mjs}
