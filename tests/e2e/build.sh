#!/usr/bin/env bash
# Builds the programs that run.sh needs, beside each other in target/debug, or where CARGO_TARGET_DIR says.
#
# usage: tests/e2e/build.sh [options for cargo, such as --offline]
set -euo pipefail
cd "$(dirname "$0")/../.."
programs=${CARGO_TARGET_DIR:-target}/debug
# A node that can damage its messages (stoq/src/garble.rs) and knows a second signature algorithm, and
# a peer that is hostile. First, as the former is built where the real one goes.
cargo build --locked "$@" -p hypermesh-node -p blockmatrix --features hypermesh-node/garble,hypermesh-node/trial-algorithm --bin hypermesh --example hostile_peer
mkdir -p "$programs/examples"
cp --remove-destination "$programs/hypermesh" "$programs/examples/gate_node"
cargo build --locked "$@" -p hypermesh-node -p gateway -p trustchain -p hypermesh-sdk --bins --examples
cargo build --locked "$@" -p hypermesh-ffi --lib
