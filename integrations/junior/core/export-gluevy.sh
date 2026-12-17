#!/usr/bin/env bash
# Only the Gluevy fork owns the Junior side of this integration. Export its
# reviewed commit, even when the clone has a different branch checked out.
set -euo pipefail
src=${1:-"$HOME/Code/gluevy-junior"}
revision=e45a6fc72b17b38e940672a12d6724ab26cfacc9
export GIT_NO_LAZY_FETCH=1 GIT_NO_REPLACE_OBJECTS=1

if ! origin=$(git -C "$src" remote get-url --all origin 2>/dev/null); then
  echo 'Pass a local gluevy/junior clone with an origin remote.' >&2
  exit 2
fi
case "${origin%.git}" in
  https://github.com/gluevy/junior|git@github.com:gluevy/junior|ssh://git@github.com/gluevy/junior) ;;
  *) echo 'Refusing this source. Junior builds require gluevy/junior as origin.' >&2; exit 2 ;;
esac
if ! git -C "$src" cat-file -e "$revision^{commit}" 2>/dev/null; then
  echo "The local gluevy/junior clone needs commit $revision." >&2
  exit 2
fi
echo "Using gluevy/junior at $revision" >&2
exec git -C "$src" archive --format=tar "$revision"
