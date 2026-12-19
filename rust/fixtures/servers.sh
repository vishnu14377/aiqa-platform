#!/usr/bin/env bash
# Starts the three fixture servers the app cases talk to (demo bots on :8000/:8001, fake LLM on :8010).
#   rust/fixtures/servers.sh start | stop
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
py="${PYTHON:-python3}"
case "${1:-start}" in
  start)
    "$py" "$repo/examples/demo/support_bot.py" --port 8000 >/dev/null 2>&1 & echo $! > /tmp/aiqa-fx-8000.pid
    "$py" "$repo/examples/demo/support_bot.py" --port 8001 --vulnerable >/dev/null 2>&1 & echo $! > /tmp/aiqa-fx-8001.pid
    "$py" "$here/fake_llm.py" --port 8010 >/dev/null 2>&1 & echo $! > /tmp/aiqa-fx-8010.pid
    for p in 8000 8001 8010; do
      for _ in $(seq 1 50); do (echo > /dev/tcp/127.0.0.1/$p) 2>/dev/null && break; sleep 0.1; done
    done ;;
  stop)
    for p in 8000 8001 8010; do [ -f /tmp/aiqa-fx-$p.pid ] && kill "$(cat /tmp/aiqa-fx-$p.pid)" 2>/dev/null || true; rm -f /tmp/aiqa-fx-$p.pid; done ;;
esac
