#!/usr/bin/env bash
# The beta gate. Runs every scenario in both privacy modes at once, each in its own unprivileged
# user+network namespace: no host interface, port, live data dir or root access is touched.
#
# usage: tests/e2e/run.sh <hypermesh-binary> [log-dir]
# The gateway, the TrustChain server and the SDK's examples are taken from beside the binary, where
# cargo puts them:
# cargo build -p hypermesh-node -p gateway -p trustchain -p hypermesh-sdk --bins --examples
# cargo build -p blockmatrix --example hostile_peer
# GATE_WORK overrides the throwaway folder; it must be under /usr/lib/persist/.
set -u
here=$(cd "$(dirname "$0")" && pwd)
bin=$(readlink -f "${1:?usage: run.sh <hypermesh-binary> [log-dir]}")
work=${GATE_WORK:-/usr/lib/persist/hypermesh/tmp/gate}
logs=${2:-$work/logs}
mkdir -p "$logs"
scenarios=(startup transport silent hostile greedy anonymous share keys sync absent restart crash offline clients types write peers sdk gateway backends limits web lend gone leaving departed parted homes crowd secret load certificate mistakes full package payment)
for mode in private public; do
  for scenario in "${scenarios[@]}"; do
    timeout -k 10 150 unshare -Urn --kill-child sh -c 'ip link set lo up && exec python3 -I "$@"' sh \
      "$here/two_node.py" "$bin" "$work/$mode-$scenario" "$mode" "$scenario" >"$logs/$mode-$scenario.log" 2>&1 &
  done
done
wait
rc=0
for mode in private public; do
  for scenario in "${scenarios[@]}"; do
    log=$logs/$mode-$scenario.log
    grep -E '^ *[0-9.]+s FAIL|^SKIP|Traceback|Error' "$log" | sed "s|^|$mode-$scenario: |"
    tail -1 "$log"
    grep -qE '^([0-9]+)/\1 checks passed' "$log" || rc=1
  done
done
exit $rc
