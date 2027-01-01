#!/usr/bin/env bash
# The tag still points to the commit checked out here, and it has no release or draft yet.
# For release.yml: needs TAG, GITHUB_REPOSITORY and a gh that may see drafts.
set -euo pipefail

# Only the full ref finds the commit of annotated tags, too, and never a branch of that name.
tagged=$(gh api "repos/$GITHUB_REPOSITORY/commits/refs/tags/$TAG" --jq .sha)
if [ "$tagged" != "$(git rev-parse HEAD)" ]; then
  echo "$TAG has moved to $tagged since this run started"
  exit 1
fi
# The list also contains drafts, for which gh would create a second one.
existing=$(gh api --paginate "repos/$GITHUB_REPOSITORY/releases" --jq '.[] | select(.tag_name == env.TAG) | .html_url')
if [ -n "$existing" ]; then
  echo "$TAG already has a release or draft; delete the draft first: $existing"
  exit 1
fi
