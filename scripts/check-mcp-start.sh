#!/bin/bash
# The MCP server answers, names its version and creates no data:
# bash scripts/check-mcp-start.sh <program> <version>
set -euo pipefail
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
request='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"ci","version":"1"}}}'
# Once with the default folder, once with an explicit one.
for options in '' "--data-dir $folder/data"; do
  # shellcheck disable=SC2086
  answer=$(echo "$request" | "$1" $options && echo end)
  echo "$answer"
  # Exactly one line, a result for this request. Without Python, which small containers lack.
  expected='^\{"jsonrpc":"2\.0","id":1,"result":\{"protocolVersion":"2025-11-25","capabilities":\{("[a-z]+":\{[^{}]*\},?)*\},'
  expected+='"serverInfo":\{"name":"mittagsband",[^{}]*"version":"'"${2//./\\.}"'"\}.*\}\}'$'\n''end$'
  [[ ${answer//[!$'\n']/} = $'\n' && $answer =~ $expected ]] ||
    { echo "Not the expected answer of version $2"; exit 1; }
done
test ! -e "$folder/data"
