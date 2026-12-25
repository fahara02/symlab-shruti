#!/bin/sh
# Builds both JavaScript packages and runs their tests inside the build container (Debian
# bookworm, x86-64): the WebAssembly package (npm/shruti) and this native one, then the tests of
# npm/shruti through both, the parity test and, with `bench`, the speed comparison. Node and the
# tools are kept under /w/target/node-test, never in the repository.
#
#   sh npm/shruti-node/scripts/container.sh [test|bench]     (default: test)
set -eu
cache=/w/target/node-test
node_version=v22.24.0
bindgen_version=0.2.130
mkdir -p "$cache"
if [ ! -x "$cache/node/bin/node" ]; then
  curl -fsSL "https://nodejs.org/dist/$node_version/node-$node_version-linux-x64.tar.xz" | tar -xJ -C "$cache"
  rm -rf "$cache/node" && mv "$cache/node-$node_version-linux-x64" "$cache/node"
fi
export PATH="$cache/node/bin:$PATH:/usr/local/cargo/bin"
export npm_config_cache="$cache/npm-cache" npm_config_update_notifier=false npm_config_fund=false npm_config_audit=false

cd /w
# The WebAssembly package, as the release workflow builds it.
if [ ! -x "$cache/tools/bin/wasm-bindgen" ] || ! "$cache/tools/bin/wasm-bindgen" --version | grep -q "$bindgen_version"; then
  cargo install --quiet --locked --root "$cache/tools" wasm-bindgen-cli --version "$bindgen_version"
fi
cargo build --quiet --release --locked --target wasm32-unknown-unknown -p shruti-wasm
"$cache/tools/bin/wasm-bindgen" --target web --no-typescript --out-dir npm/shruti/pkg --out-name shruti_wasm \
  target/wasm32-unknown-unknown/release/shruti_wasm.wasm
(cd npm/shruti && node scripts/after-build.js && npm test)

# The native package, with the napi-rs command line.
cd /w/npm/shruti-node
cli_version=$(node -p "require('./package.json').devDependencies['@napi-rs/cli']")
if [ ! -x "$cache/napi-$cli_version/node_modules/.bin/napi" ]; then
  npm install --no-progress --prefix "$cache/napi-$cli_version" "@napi-rs/cli@$cli_version"
fi
export PATH="$cache/napi-$cli_version/node_modules/.bin:$PATH"
npm run build
ls -l shruti-node.*.node
npm test
[ "${1:-test}" = bench ] && npm run bench
exit 0
