#!/usr/bin/env bash
# Run in the Compose project root. Archive the entire private volume with all writers stopped.
set -euo pipefail
umask 077
compose=(docker compose --env-file .env.production -f docker-compose.prod.yml)
data=("${compose[@]}" run --rm --no-deps -T --entrypoint sh app -ec)
archive=${2:?usage: deploy/workspace.sh backup|restore archive.tgz}

case "${1:-}" in
  backup)
    [[ ! -e "$archive" ]] || { echo "Backup already exists" >&2; exit 1; }
    "${compose[@]}" ps --services --status running app | grep -qx app
    tmp=$(mktemp "$archive.XXXXXXXX")
    trap 'rm -f "$tmp"; "${compose[@]}" start app' EXIT
    "${compose[@]}" stop app
    "${data[@]}" '
      cd /app/data
      test -s workspace.redb
      test -s workspace.redb.auth.redb
      tar -czf - .
    ' > "$tmp"
    tar -tzf "$tmp" >/dev/null
    mv "$tmp" "$archive"
    ;;
  restore)
    # Extract only a trusted backup into an empty volume. Never overwrite an existing workspace.
    tar -tzf "$archive" ./workspace.redb ./workspace.redb.auth.redb >/dev/null
    running=$("${compose[@]}" ps -q app)
    if [[ -n "$running" ]]; then
      echo "Stop the app before restoring" >&2
      exit 1
    fi
    "${data[@]}" '
      cd /app/data
      test -z "$(ls -A)" || { echo "Workspace is not empty" >&2; exit 1; }
      tar -xzf -
      test -s workspace.redb
      test -s workspace.redb.auth.redb
    ' < "$archive"
    ;;
  *) echo "Usage: deploy/workspace.sh backup|restore archive.tgz" >&2; exit 2 ;;
esac
