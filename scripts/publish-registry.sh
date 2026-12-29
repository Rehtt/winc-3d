#!/usr/bin/env bash
set -euo pipefail

if [[ -z "${GH_TOKEN:-}" ]]; then
  echo '::error::请配置仓库 Secret WINC_REGISTRY_TOKEN 后重跑 registry 作业。'
  exit 1
fi

registry=DEEIX-AI/winc-registry
plugin=plugins/winc-3d

# wp --json 失败时也把错误写到标准输出，命令替换会吞掉这段诊断。
publish_registration() {
  local result status
  result=$(wp publish "$plugin" --yes --json "$@") || {
    status=$?
    jq -er '.error // empty' <<< "$result" >&2 || printf '%s\n' "$result" >&2
    return "$status"
  }
  printf '%s\n' "$result"
}

id=$(jq -er '.id' "$plugin/plugin.json")
version=$(jq -er '.version' "$plugin/plugin.json")
login=$(gh api user --jq .login)
# wp 0.1.5 为首次登记和版本更新使用同一种分支名。
branch="register-$id-$version"
head="$login:$branch"
prs=$(gh api "repos/$registry/pulls?state=all&head=$head")
url=$(jq -r '.[0].html_url // empty' <<< "$prs")

if [[ -n "$url" ]]; then
  if [[ $(jq -r '.[0].state' <<< "$prs") == closed ]]; then
    if [[ $(jq -r '.[0].merged_at' <<< "$prs") == null ]]; then
      echo "::error::该版本的收录 PR 已关闭，请检查 $url"
      exit 1
    fi
    echo "已合并 $url"
    exit 0
  fi
elif git ls-remote --exit-code "https://github.com/$login/winc-registry.git" "refs/heads/$branch" >/dev/null 2>&1; then
  # wp 可能已经写入 fork，但在创建 PR 前中断。仅续用与本次登记完全一致的分支。
  proposal=$(publish_registration --dry-run)
  existing=$(gh api -H 'Accept: application/vnd.github.raw+json' \
    "repos/$login/winc-registry/contents/plugins/$id.toml?ref=$branch")
  if [[ "$existing" != "$(jq -er .registration <<< "$proposal")" ]]; then
    echo "::error::fork 中 $branch 的登记内容与本次提交不一致。"
    exit 1
  fi
  url=$(gh pr create --repo "$registry" --base main --head "$head" \
    --title "$(jq -er .title <<< "$proposal")" --body "$(jq -er .body <<< "$proposal")")
else
  proposal=$(publish_registration)
  url=$(jq -er .pullRequest <<< "$proposal")
fi

# 只替换 CI 管理的段落，保留 wp 生成的审核信息和人工补充的说明。
notes=$(gh release view "$GITHUB_REF_NAME" --repo "$GITHUB_REPOSITORY" --json body --jq '.body // empty')
if [[ ! "$notes" =~ [^[:space:]] ]]; then
  echo "::error::发布说明为空，请检查 $GITHUB_REF_NAME 的 Release 正文。"
  exit 1
fi
run_url="$GITHUB_SERVER_URL/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID"
start='<!-- winc-3d:release:start -->'
end='<!-- winc-3d:release:end -->'
section=$(
  printf '%s\n## Changes\n\n%s\n\n' "$start" "$notes"
  echo 'The bundled process runs with `--winc` for local previews. It requires a wgpu-compatible driver and GTK 3 on Linux.'
  printf '\n[GitHub Actions build](%s) · [Release](%s/%s/releases/tag/%s)\n%s' \
    "$run_url" "$GITHUB_SERVER_URL" "$GITHUB_REPOSITORY" "$GITHUB_REF_NAME" "$end"
)
endpoint="repos/$registry/pulls/${url##*/}"
body=$(gh api "$endpoint" --jq .body)
if [[ "$body" == *"$start"*"$end"* ]]; then
  updated="${body%%"$start"*}$section${body#*"$end"}"
else
  updated="$body"$'\n\n'"$section"
fi
if [[ "$updated" != "$body" ]]; then
  printf '%s' "$updated" | gh api --method PATCH "$endpoint" -F body=@- --silent
fi
echo "Winc Registry PR: $url" | tee -a "$GITHUB_STEP_SUMMARY"
