#!/usr/bin/env bash
# Pull the official Herdr master branch into this private checkout.
# Usage: scripts/sync-upstream.sh [--push]
set -euo pipefail

push=false
for arg in "$@"; do
    case "$arg" in
        --push) push=true ;;
        -h|--help)
            echo "Usage: $0 [--push]"
            echo "  --push  push master to origin after a successful merge"
            exit 0
            ;;
        *)
            echo "Unknown argument: $arg" >&2
            exit 1
            ;;
    esac
done

repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_dir"

if [[ "$(git symbolic-ref --quiet --short HEAD || true)" != "master" ]]; then
    echo "Switch to master before pulling upstream changes." >&2
    exit 1
fi

if [[ -n "$(git status --porcelain)" ]]; then
    echo "Commit or stash your local changes before pulling upstream changes." >&2
    exit 1
fi

if git rev-parse --quiet --verify MERGE_HEAD >/dev/null; then
    echo "Finish the existing merge before pulling upstream changes." >&2
    exit 1
fi

if [[ "$(git remote get-url upstream)" != "https://github.com/herdrdev/herdr.git" ]]; then
    echo "Expected upstream to point to https://github.com/herdrdev/herdr.git." >&2
    exit 1
fi

git fetch upstream refs/heads/master:refs/remotes/upstream/master
if ! git merge --no-edit upstream/master; then
    if git rev-parse --quiet --verify MERGE_HEAD >/dev/null; then
        git merge --abort
    fi
    echo "Upstream could not be merged automatically; your local commits are preserved." >&2
    exit 1
fi

if [[ "$push" == true ]]; then
    git push origin master
    echo "Upstream changes pulled and pushed to origin."
else
    echo "Upstream changes pulled. Run 'git push origin master' (or rerun with --push) to update your private repository."
fi
echo "Pushing master publishes a fork release; run 'herdr update' outside Herdr once it finishes."
