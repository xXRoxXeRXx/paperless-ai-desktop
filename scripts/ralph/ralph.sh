#!/usr/bin/env bash
# Ralph loop: runs Claude Code headless, one fresh context per iteration, until
# every story in prd.json passes or the iteration limit is reached.
#
# Usage:  scripts/ralph/ralph.sh [max_iterations]      (default 10)
# Needs:  claude (Claude Code CLI), python, git. On Windows run it in Git Bash.
#
# Permissions: by default Claude may edit files and run only the commands listed
# in ALLOWED_TOOLS; `git push` is blocked. Override everything with CLAUDE_FLAGS,
# e.g. CLAUDE_FLAGS="--dangerously-skip-permissions" (only in a sandbox/VM).

set -euo pipefail

MAX_ITERATIONS="${1:-10}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
PROMPT_FILE="$SCRIPT_DIR/prompt.md"
PRD_FILE="$REPO_ROOT/prd.json"
LOG_DIR="$SCRIPT_DIR/logs"

ALLOWED_TOOLS=(
  "Read" "Edit" "Write" "Glob" "Grep" "WebFetch" "WebSearch"
  "Bash(npm:*)" "Bash(npx:*)" "Bash(node:*)"
  "Bash(cargo:*)" "Bash(rustc:*)" "Bash(rustup:*)"
  "Bash(git:*)"
  "Bash(ls:*)" "Bash(cat:*)" "Bash(head:*)" "Bash(tail:*)" "Bash(wc:*)"
  "Bash(mkdir:*)" "Bash(cp:*)" "Bash(mv:*)" "Bash(rm:*)" "Bash(touch:*)"
  "Bash(find:*)" "Bash(grep:*)" "Bash(sed:*)" "Bash(diff:*)"
  "Bash(python:*)" "Bash(cd:*)" "Bash(pwd)" "Bash(echo:*)"
)

remaining() {
  python -c "import json,sys; d=json.load(open(sys.argv[1],encoding='utf-8')); print(sum(1 for s in d['userStories'] if not s['passes']))" "$PRD_FILE"
}

cd "$REPO_ROOT"
mkdir -p "$LOG_DIR"

if [[ -n "${CLAUDE_FLAGS:-}" ]]; then
  # shellcheck disable=SC2206
  FLAGS=($CLAUDE_FLAGS)
else
  FLAGS=(--permission-mode acceptEdits --allowedTools "${ALLOWED_TOOLS[@]}" --disallowedTools "Bash(git push:*)")
fi

echo "Ralph: up to $MAX_ITERATIONS iterations, $(remaining) stories open."

for ((i = 1; i <= MAX_ITERATIONS; i++)); do
  open="$(remaining)"
  if [[ "$open" == "0" ]]; then
    echo "Ralph: all stories pass."
    exit 0
  fi

  log="$LOG_DIR/$(date +%Y%m%d-%H%M%S)-iteration-$i.log"
  echo "=== Iteration $i/$MAX_ITERATIONS ($open open) – log: $log"

  output="$(claude -p "$(cat "$PROMPT_FILE")" "${FLAGS[@]}" 2>&1 | tee "$log")" || true

  if grep -q "<promise>COMPLETE</promise>" <<<"$output"; then
    echo "Ralph: complete after $i iterations."
    exit 0
  fi
  sleep 2
done

echo "Ralph: stopped after $MAX_ITERATIONS iterations, $(remaining) stories still open."
exit 1
