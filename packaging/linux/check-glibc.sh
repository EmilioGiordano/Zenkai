#!/usr/bin/env bash
# check-glibc.sh <newest allowed version> <program>...
# A program built on a newer system than the user's does not start there.
set -euo pipefail
limit=$1
shift
for program in "$@"; do
  newest=$(grep -aoE 'GLIBC_[0-9]+\.[0-9]+' "$program" | sed 's/GLIBC_//' | sort -uV | tail -1) || true
  [ -n "$newest" ] || { echo "$program: no C library version found" >&2; exit 1; }
  if [ "$(printf '%s\n%s\n' "$newest" "$limit" | sort -V | tail -1)" != "$limit" ]; then
    echo "$program asks for GLIBC $newest, newer than $limit" >&2
    exit 1
  fi
  echo "$program: GLIBC $newest"
done
