#!/usr/bin/env bash
# Usage: scripts/wait-udp.sh PORT [PID]
# Waits up to 10 s for something to listen on UDP PORT. With PID, fails as soon
# as that process exits, so a server that dies at startup isn't waited on.
set -euo pipefail
port=$1 pid=${2:-}
for _ in $(seq 100); do
    [[ -n $(ss -Hlun "sport = :$port") ]] && exit 0
    if [[ -n $pid ]] && ! kill -0 "$pid" 2>/dev/null; then
        echo "server for port $port exited" >&2
        exit 1
    fi
    sleep 0.1
done
echo "nothing listening on UDP $port after 10 s" >&2
exit 1
