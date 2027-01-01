#!/usr/bin/env bash
# The beta gate. Runs every scenario in both privacy modes, each in its own unprivileged user+network
# namespace: no host interface, port, live data dir or root access is touched. As many run at once as
# the processors can take, for a node that waits for its turn looks like one that does not answer.
#
# usage: tests/e2e/run.sh <hypermesh-binary> [log-dir]
# The other programs are taken from beside the binary, where build.sh puts them.
# GATE_WORK says where the nodes keep their data meanwhile; a gigabyte or two, best in memory if the disk is slow.
set -u
here=$(cd "$(dirname "$0")" && pwd)
bin=$(readlink -f "${1:?usage: run.sh <hypermesh-binary> [log-dir]}")
work=${GATE_WORK:-${TMPDIR:-/var/tmp}/hypermesh-gate}
logs=${2:-$work/logs}
mkdir -p "$logs"
at_once=$((3 * $(nproc)))
scenarios=(startup transport silent hostile garbled odd greedy stalled slow lossy anonymous share keys sync absent restart crash offline clients types write peers sdk library gateway backends limits web lend gone leaving departed parted homes crowd secret load certificate rekey mistakes full package payment storm through unseen)
for mode in private public; do
  for scenario in "${scenarios[@]}"; do
    while [ "$(jobs -rp | wc -l)" -ge "$at_once" ]; do wait -n; done
    timeout -k 10 300 unshare -Urnm --kill-child sh -c 'ip link set lo up && exec python3 -I "$@"' sh \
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
