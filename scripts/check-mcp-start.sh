#!/bin/bash
# The MCP server answers, names its version and creates no data:
# bash scripts/check-mcp-start.sh <program> <version>
set -euo pipefail
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
mkdir "$folder/home"
export HOME=$folder/home
if [ "${OS:-}" = Windows_NT ]; then
  USERPROFILE=$(cygpath -w "$HOME")
  export USERPROFILE
fi
request='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"ci","version":"1"}}}'

check() {
  local answer start end
  answer=$(echo "$request" | "$@" && echo end)
  echo "$answer"
  # Exactly one line, a result for this request. Without Python, which small containers lack.
  start='^\{"jsonrpc":"2\.0","id":1,"result":\{"protocolVersion":"2025-11-25","capabilities":\{("[a-z]+":\{[^{}]*\},?)*\},'
  start+='"serverInfo":\{"name":"mittagsband",[^{}]*'
  end='\}.*\}\}'$'\n''end$'
  [[ ${answer//[!$'\n']/} = $'\n' && $answer =~ $start"\"version\":\"$version\""$end ]] ||
    { echo "Not the expected answer of version $version"; exit 1; }
}

program=$1 version=$2
# Once with the default folder, once with an explicit one.
check "$program"
check "$program" --data-dir "$folder/data"
if [ -e "$folder/data" ] || [ -n "$(ls -A "$HOME")" ]; then
  echo 'Created without consent:'
  ls -lAR "$folder"
  exit 1
fi
