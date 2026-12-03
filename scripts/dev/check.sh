#!/usr/bin/env bash
# Usage: scripts/dev/check.sh <quick|test|full> [--worktree <path>] [--crates a,b] [-- <test filter args>]
# Checks a snapshot of a worktree in one shared build checkout, one cargo at a time per machine.
set -uo pipefail

usage() { sed -n 2p "$0" | sed 's/^# //' >&2; exit 2; }

mode=${1:-}
case "$mode" in quick | test | full) shift ;; *) usage ;; esac
worktree=. crates_arg= filter=()
while [ $# -gt 0 ]; do
  case "$1" in
    --worktree) worktree=${2:?}; shift 2 ;;
    --crates) crates_arg=${2:?}; shift 2 ;;
    --) shift; filter=("$@"); break ;;
    *) usage ;;
  esac
done

command -v jq >/dev/null || { echo "jq is missing: install it (https://jqlang.org)" >&2; exit 2; }
if [ "$mode" != quick ] && ! cargo nextest --version >/dev/null 2>&1; then
  echo "cargo-nextest is missing: cargo install cargo-nextest --locked" >&2
  exit 2
fi

case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*) default_root=C:/yien-compiled/zenkai/src ;;
  *) default_root=${XDG_CACHE_HOME:-$HOME/.cache}/zenkai-check ;;
esac
root=${ZENKAI_BUILD_ROOT:-$default_root}
checkout=$root/tree lock=$root/lock logs=$root/logs
jobs=${ZENKAI_CHECK_JOBS:-16}
export CARGO_TARGET_DIR=$root/target CARGO_PROFILE_DEV_DEBUG=0 CARGO_TERM_COLOR=never
mkdir -p "$logs" || exit 2

worktree=$(git -C "$worktree" rev-parse --show-toplevel) || exit 2
branch=$(git -C "$worktree" rev-parse --abbrev-ref HEAD)
[ "$branch" = HEAD ] && branch=$(basename "$worktree")
branch=${branch//\//-}

index= holding= me=
# A holder interrupted before writing its owner still removes its own empty lock.
release() {
  [ -n "$holding" ] || return
  local owner
  owner=$(cat "$lock/owner" 2>/dev/null)
  [ "$owner" = "$me" ] || [ -z "$owner" ] || return
  rm -f "$lock"/owner* && rmdir "$lock"
}
cleanup() { [ -n "$index" ] && rm -f "$index"; release; }
trap cleanup EXIT
trap 'exit 130' INT TERM

# The snapshot is taken before waiting for the lock, so the worktree can keep changing meanwhile.
# A temporary index keeps the real one untouched; starting from a copy reuses its stat cache.
index=$(mktemp "${TMPDIR:-/tmp}/zenkai-index.XXXXXX") || exit 2
cp "$(git -C "$worktree" rev-parse --path-format=absolute --git-path index)" "$index" || rm -f "$index"
GIT_INDEX_FILE=$index git -C "$worktree" add -A -- . ':!.claude/worktrees' || exit 2
tree=$(GIT_INDEX_FILE=$index git -C "$worktree" write-tree) || exit 2
rm -f "$index"

base=$(git -C "$worktree" merge-base HEAD origin/next 2>/dev/null ||
  git -C "$worktree" merge-base HEAD origin/main) || exit 2

# Usage: lock_is_stale <owner text>. The owner text is "<pid> <start time> <command>".
lock_is_stale() {
  local pid started now
  now=$(date +%s)
  if [ -z "$1" ]; then
    # A holder that died between mkdir and writing its owner leaves an empty lock.
    started=$(stat -c %Y "$lock" 2>/dev/null || stat -f %m "$lock" 2>/dev/null) || return 1
    [ $((now - started)) -gt 300 ]
    return
  fi
  read -r pid started _ <<<"$1"
  [[ "$started" =~ ^[0-9]+$ ]] || started=0
  # Windows reuses pids, so a live pid behind a lock older than any check is someone else.
  ! kill -0 "$pid" 2>/dev/null || [ $((now - started)) -gt 10800 ]
}

announced=
until mkdir "$lock" 2>/dev/null; do
  owner=$(cat "$lock/owner" 2>/dev/null)
  if lock_is_stale "$owner"; then
    # The rename lets one waiter win. If the lock it moved is not the one it judged stale,
    # another waiter already replaced it, so it goes back.
    stale=$lock.stale.$$
    if mv "$lock" "$stale" 2>/dev/null; then
      if [ "$(cat "$stale/owner" 2>/dev/null)" = "$owner" ]; then
        echo "== took over a stale build lock: ${owner:-no owner}"
        rm -f "$stale"/owner*
        rmdir "$stale"
      elif [ ! -e "$lock" ]; then
        mv "$stale" "$lock"
      fi
    fi
    continue
  fi
  [ -z "$announced" ] && echo "== waiting for the build lock, held by: ${owner:-starting}" && announced=1
  sleep 5
done
holding=1
# Stamped when the lock is taken, so time spent waiting never makes a live holder look stale.
me="$$ $(date +%s) check.sh $mode $branch"
echo "$me" >"$lock/owner.$$" && mv "$lock/owner.$$" "$lock/owner" || exit 2

if [ ! -e "$checkout/.git" ]; then
  git -C "$worktree" worktree add --detach "$checkout" "$base" >/dev/null || exit 2
fi
# read-tree rewrites only the files that differ, so mtimes stay truthful for cargo; checkout
# then restores any file a previous run rewrote (Cargo.lock) whose index entry did not change.
git -C "$checkout" read-tree --reset -u "$tree" && git -C "$checkout" checkout -- . || exit 2
# Files a run left behind, such as proptest regression seeds, would leak into the next branch.
git -C "$checkout" clean -fdq || exit 2
cd "$checkout" || exit 2

meta=$(cargo metadata --no-deps --format-version 1) || exit 2
members=$(jq -r '.workspace_root as $r | .packages[] | "\(.name) \(.manifest_path | ltrimstr($r)
  | gsub("\\\\"; "/") | ltrimstr("/") | rtrimstr("Cargo.toml")) \([.dependencies[].name] | join(" "))"' <<<"$meta" | tr -d '\r')
vendor_changed=
selected=" "
while IFS= read -r -d '' path; do
  member=
  while read -r name dir _; do
    [ -n "$dir" ] && [[ "$path" == "$dir"* ]] && member=$name
  done <<<"$members"
  case "$path" in
    *.md | docs/* | .github/* | scripts/pr/*) ;;
    vendor/*) vendor_changed=1; selected+="ironcalc ironcalc_base " ;;
    *)
      if [ -n "$member" ]; then
        selected+="$member "
      else
        # Shared fixtures, manifests and tooling reach every crate, so none can be skipped.
        selected+="$(cut -d' ' -f1 <<<"$members" | tr '\n' ' ')"
      fi
      ;;
  esac
done < <(git diff -z --name-only --no-renames "$base" "$tree")
crates=()
if [ -n "$crates_arg" ]; then
  IFS=, read -r -a crates <<<"$crates_arg"
else
  # Dependents of a touched crate are checked too: a changed signature breaks them, not it.
  grown=1
  while [ -n "$grown" ]; do
    grown=
    while read -r name _ deps; do
      [[ "$selected" == *" $name "* ]] && continue
      for dep in $deps; do
        if [[ "$selected" == *" $dep "* ]]; then selected+="$name "; grown=1; break; fi
      done
    done <<<"$members"
  done
  while read -r name _; do
    [[ "$selected" == *" $name "* ]] && crates+=("$name")
  done <<<"$members"
fi
echo "== crates ${crates[*]:-none}${vendor_changed:+, vendor changed}"
packages=()
for crate in ${crates[@]+"${crates[@]}"}; do packages+=(-p "$crate"); done

failed=
# Usage: step <name> <command...>; the full output goes to the log, a summary line to stdout.
step() {
  local name=$1 log="$logs/$branch-$1.log"
  shift
  if "$@" >"$log" 2>&1; then return 0; fi
  failed=1
  echo "== $name FAILED, full log: $log"
  awk '/^error|^ +FAIL|panicked at|^failures:/ { found = 1 } found' "$log" | head -40
  return 1
}

step fmt cargo fmt --check && echo "== fmt ok"
if [ ${#crates[@]} -gt 0 ]; then
  step clippy cargo clippy -j "$jobs" "${packages[@]}" --all-targets -- -D warnings && echo "== clippy ok"
  if [ "$mode" != quick ]; then
    [ "$mode" = full ] && filter=()
    step nextest cargo nextest run --build-jobs "$jobs" --test-threads 8 "${packages[@]}" ${filter[@]+"${filter[@]}"}
    summary=$(grep -E '^ *Summary ' "$logs/$branch-nextest.log" | tail -1 | sed 's/.*\] *//')
    echo "== nextest ${summary:-no summary, see $logs/$branch-nextest.log}"
  fi
  if [ "$mode" = full ]; then
    # cargo test --doc refuses a package without a library target.
    libraries=()
    for crate in "${crates[@]}"; do
      jq -e --arg c "$crate" '.packages[] | select(.name == $c) | .targets[] | select(.kind[] == "lib")' \
        <<<"$meta" >/dev/null && libraries+=(-p "$crate")
    done
    if [ ${#libraries[@]} -gt 0 ] && step doctest cargo test --doc -j "$jobs" "${libraries[@]}"; then
      awk '/^test result:/ { p += $4; f += $6 } END { print "== doctest " p " passed " f " failed" }' \
        "$logs/$branch-doctest.log"
    fi
  fi
fi

if [ "$mode" = full ] && [ -n "$vendor_changed" ]; then
  for crate in ironcalc_base ironcalc; do
    [ -f "vendor/$crate/Cargo.toml" ] || continue
    # Same opt-level as CI's vendor job: debug assertions stay on and the suites run fast.
    CARGO_PROFILE_DEV_OPT_LEVEL=2 step "vendor-$crate" cargo test -j "$jobs" \
      --manifest-path "vendor/$crate/Cargo.toml" --target-dir "$CARGO_TARGET_DIR/vendor-$crate" &&
      echo "== vendor $crate ok"
  done
fi

[ -n "$failed" ] && exit 1
if [ "$mode" != quick ] && [ ${#crates[@]} -eq 0 ]; then
  echo "== no crates selected"
else
  echo "== all ok"
fi
