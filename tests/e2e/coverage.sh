#!/usr/bin/env bash
# Counts the lines the beta gate runs: builds its programs instrumented, in a folder of their own, runs
# every scenario and writes an lcov report with paths below the checkout. scripts/coverage.py joins it
# with what the unit tests run. Fails when a scenario fails.
#
# usage: tests/e2e/coverage.sh <report.lcov> [log-dir]
# llvm-profdata and llvm-cov must be of the LLVM that rustc was built with (rustup: component llvm-tools).
# COVERAGE_WORK overrides the folder for programs (about 3 GB) and counts.
set -euo pipefail
report=$(realpath -m "${1:?usage: coverage.sh <report.lcov> [log-dir]}")
cd "$(dirname "$0")/../.."
work=$(realpath -m "${COVERAGE_WORK:-target/gate-coverage}")
logs=$(realpath -m "${2:-$work/logs}")
programs=$work/debug
examples=(crowd hostile_peer tour vehicle)
rm -rf "$work/counts"
mkdir -p "$work/counts"

# Build scripts and macros are instrumented too and would leave their counts in the source folders.
LLVM_PROFILE_FILE=$work/counts/building/%m.profraw RUSTFLAGS="-C instrument-coverage" CARGO_TARGET_DIR=$work CARGO_BUILD_BUILD_DIR=$work \
  cargo build --locked -p hypermesh-node -p gateway -p trustchain -p hypermesh-sdk -p blockmatrix --bins "${examples[@]/#/--example=}"

# Processes of one program add to the same eight files.
LLVM_PROFILE_FILE=$work/counts/%8m.profraw tests/e2e/run.sh "$programs/hypermesh" "$logs"

llvm-profdata merge --sparse "$work"/counts/*.profraw -o "$work/counts/gate.profdata"
llvm-cov export --format=lcov --skip-functions --instr-profile "$work/counts/gate.profdata" "$programs/hypermesh" \
  --object "$programs/gateway" --object "$programs/trustchain-http3-server" "${examples[@]/#/--object=$programs/examples/}" |
  awk -v root="SF:$PWD/" '/^SF:/ { ours = index($0, root) == 1; $0 = "SF:" substr($0, length(root) + 1) } ours' >"$report"
