#!/usr/bin/env bash
# A builder's Monitor of its own pull request (/implement, "Commit and push"): one line per failed job of the pull
# request's head, checked every 3 minutes, as the maintainer's monitor.sh is, until the pull request merges or closes.
# It reads GitHub's REST API: on 12-09 builders' watches of `gh pr view` in a loop with no pause spent the account's
# GraphQL limit by 14:19Z, and every gh call of the loop that reads GraphQL failed until it reset.
pr=${1:?usage: watch_pr.sh <pull request number>}
repo=heyJordanParker/php-sharp
seen=$(mktemp)
while true; do
  read -r state merged head < <(gh api "repos/$repo/pulls/$pr" --jq '"\(.state) \(.merged) \(.head.sha)"')
  if [[ $merged == true ]]; then
    echo "#$pr merged"
    exit 0
  fi
  if [[ $state == closed ]]; then
    echo "#$pr closed unmerged"
    exit 0
  fi
  gh api --paginate "repos/$repo/commits/$head/check-runs?per_page=100" \
    --jq '.check_runs[]|select(.conclusion=="failure" or .conclusion=="timed_out")|"failed: \(.name) at \(.head_sha[0:11]): \(.html_url)"' \
    | while IFS= read -r line; do
        grep -qxF "$line" "$seen" || { echo "$line" >> "$seen"; echo "$line"; }
      done
  sleep 180
done
