#!/usr/bin/env bash
set -euo pipefail

sdk=$(cd "$(dirname "$0")" && pwd)
mode=${1:?Specify build or test}
packages=${2:?Specify a package directory}
if [[ "$mode" == build ]]; then
  mkdir -p "$packages"
fi
packages=$(cd "$packages" && pwd)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

# Keep build products and installed dependencies outside the checkout.
mkdir "$stage/sdk-node"
cp "$sdk/typescript/"{package.json,package-lock.json,tsconfig.json,index.ts,ai-sdk.ts,index.test.ts} "$stage/sdk-node/"
(cd "$stage/sdk-node" && npm ci --ignore-scripts --no-audit --no-fund)

case "$mode" in
  build)
    cp -R "$sdk/python" "$stage/python"
    python3 -m pip wheel --no-deps --wheel-dir "$packages" "$stage/python"
    (cd "$stage/sdk-node" && npm run build && npm pack --ignore-scripts --pack-destination "$packages")
    ;;
  test)
    python3 -m venv "$stage/venv"
    "$stage/venv/bin/python" -m pip install --no-index --no-deps "$packages"/sotto_broker-*.whl
    mkdir "$stage/consumer"
    cp "$sdk/compatibility/"* "$stage/consumer/"
    cp "$sdk/python/tests/test_broker.py" "$stage/consumer/"
    (cd "$stage/consumer" && "$stage/venv/bin/python" -I -m unittest discover && \
      "$stage/venv/bin/python" -I python_consumer.py)
    "$stage/venv/bin/python" -I -m unittest discover -s "$sdk/qualification"
    # Exercise the optional extra only after the standalone wheel has passed.
    # LangChain Core 1.9 requires Python 3.11 or later.
    wheel=("$packages"/sotto_broker-*.whl)
    cat > "$stage/langchain-constraints.txt" <<'EOF'
langchain-core==1.7.7; python_version < "3.11"
langchain-core==1.9.5; python_version >= "3.11"
EOF
    "$stage/venv/bin/python" -m pip install -c "$stage/langchain-constraints.txt" "${wheel[0]}[langchain]"
    "$stage/venv/bin/python" -I "$stage/consumer/langchain_consumer.py"
    (cd "$stage/sdk-node" && npm test)
    (
      cd "$stage/consumer"
      npm install --offline --ignore-scripts --no-audit --no-fund "$packages"/sotto-broker-*.tgz
      node node_consumer.mjs
      "$stage/sdk-node/node_modules/.bin/tsc" --noEmit --strict --module NodeNext \
        --target ES2022 --lib ES2022,DOM types_consumer.mts
      # Keep framework dependencies out of the standalone package checks above.
      ln -s "$stage/sdk-node/node_modules" "$stage/node_modules"
      node ai_sdk_consumer.mjs
      "$stage/sdk-node/node_modules/.bin/tsc" --noEmit --strict --module NodeNext \
        --target ES2022 --lib ES2022,DOM ai_sdk_types.mts
    )
    ;;
  *)
    echo "Expected build or test, got $mode" >&2
    exit 2
    ;;
esac
