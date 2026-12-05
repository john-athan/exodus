#!/bin/bash
# Run a command and kill it when its resident memory passes a ceiling (macOS ignores
# ulimit -v, so this polls). Every analysis run over the corpus goes through this.
# Usage: memcap.sh <MB> <command...>
set -u
limit_kb=$(( $1 * 1024 ))
shift
"$@" &
pid=$!
while kill -0 "$pid" 2>/dev/null; do
  rss=$(ps -o rss= -p "$pid" 2>/dev/null | tr -d ' ')
  if [ -n "$rss" ] && [ "$rss" -gt "$limit_kb" ]; then
    kill -9 "$pid"
    echo "memcap: killed $* at ${rss} KB (limit ${limit_kb} KB)" >&2
    exit 137
  fi
  sleep 0.2
done
wait "$pid"
