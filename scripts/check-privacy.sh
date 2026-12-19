#!/usr/bin/env bash
# Scan tracked and non-ignored working tree files. Report filenames only.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
export LC_ALL=C

patterns=(
  '/[U]sers/'
  '[[:alnum:]-]+[.][Ll][Oo][Cc][Aa][Ll]([^[:alnum:].-]|$)'
  'your[-]org'
  '[-]{5}BEGIN ([A-Z0-9]+ )*PRIVATE KEY[-]{5}'
  '(gh[pousr]_[[:alnum:]]{20,}|github_pat_[[:alnum:]_]{20,})'
  '(AKIA|ASIA)[A-Z0-9]{16}'
  'xox[baprs]-[[:alnum:]-]{12,}'
  'sk-(proj-)?[[:alnum:]_-]{20,}'
)
args=()
for pattern in "${patterns[@]}"; do args+=(-e "$pattern"); done
if git grep --untracked --exclude-standard -a -l -E "${args[@]}" -- .; then
  echo 'Privacy check failed. Inspect the files listed above.' >&2
  exit 1
else
  status=$?
  if [[ $status != 1 ]]; then exit "$status"; fi
fi
echo 'Privacy check passed.'
