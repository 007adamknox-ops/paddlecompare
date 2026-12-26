#!/usr/bin/env bash
# Puts the list from source.sh online, as the branch `fedora` of this
# repository: publish-source.sh FOLDER. The branch holds nothing else, and
# only its newest state. Lists for other Fedora releases stay.
set -euo pipefail
folder=$(realpath "$1")

work=$(mktemp -d)
here=$PWD
tidy() {
  cd "$here"
  git worktree remove --force "$work/fedora" || true
  git branch --quiet -D the-list 2> /dev/null || true
  rm -rf "$work"
}
trap tidy EXIT
git worktree add --quiet --detach "$work/fedora"
old=""
if git fetch --quiet --depth 1 origin fedora; then old=$(git rev-parse FETCH_HEAD); fi
cd "$work/fedora"
git checkout --quiet --orphan the-list
git rm -r --quiet --force --cached .
git clean -d --force --quiet -x
if [ -n "$old" ]; then git checkout --quiet "$old" -- .; fi
for release in "$folder"/*/*; do
  place=${release#"$folder/"}
  rm -rf "$place"
  mkdir -p "$place"
  cp -r "$release/." "$place/"
done
git add --all --force
git -c user.name="github-actions[bot]" -c user.email="41898282+github-actions[bot]@users.noreply.github.com" \
  commit --quiet -m "The newest version for Fedora"
git push --quiet --force origin HEAD:refs/heads/fedora
