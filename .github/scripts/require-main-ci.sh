#!/usr/bin/env bash
set -euo pipefail

api="repos/${GITHUB_REPOSITORY}/actions"
query="event=push&branch=main&head_sha=${GITHUB_SHA}&per_page=100"
echo "Waiting for main push CI for ${GITHUB_REPOSITORY}@${GITHUB_SHA}"
for ((poll=0; poll<80; poll++)); do
  run=$(gh api --paginate "$api/workflows/ci.yml/runs?$query" |
    jq -sc --arg sha "$GITHUB_SHA" --arg repo "$GITHUB_REPOSITORY_ID" '
      [.[].workflow_runs[] | select(.path == ".github/workflows/ci.yml" and
        .event == "push" and .head_branch == "main" and .head_sha == $sha and
        (.head_repository.id | tostring) == $repo)]
      | max_by(.run_number)')
  if [[ $(jq -r '.status' <<< "$run") == completed ]]; then
    read -r id attempt conclusion url < <(jq -r '[.id,.run_attempt,.conclusion,.html_url] | @tsv' <<< "$run")
    echo "$url/attempts/$attempt concluded $conclusion"
    [[ $conclusion == success ]] || exit 1
    failed_jobs=$(gh api --paginate "$api/runs/$id/jobs?filter=all&per_page=100" |
      jq -sr --argjson attempt "$attempt" '
        [.[].jobs[] | select(.run_attempt <= $attempt)] as $jobs |
        ["ci-validate","snapshot-validate"][] as $name |
        [$jobs[] | select(.name == $name)] | group_by(.run_attempt) | last |
        select(length != 1 or .[0].conclusion != "success") | $name')
    if [[ -n $failed_jobs ]]; then
      echo "Missing, ambiguous or unsuccessful jobs on $url/attempts/$attempt: $failed_jobs" >&2
      exit 1
    fi
    exit 0
  fi
  sleep 15
done
echo "Timed out waiting for main push CI for $GITHUB_SHA (last run: $(jq -r '.html_url // "not found"' <<< "$run"))" >&2
exit 1
