#!/bin/sh
# Copies the Token API contract from sakala-api into api/token-v1.json.
#
#   scripts/update-contract.sh [git ref of sakala-api]
set -eu

ref=${1:-main}
target=$(dirname "$0")/../api/token-v1.json
download=$(mktemp)
trap 'rm -f "$download"' EXIT
curl --proto '=https' --fail --silent --show-error --location --output "$download" \
    "https://raw.githubusercontent.com/gmedia/sakala-api/$ref/docs/openapi/token-v1.json"
cat "$download" >"$target"
