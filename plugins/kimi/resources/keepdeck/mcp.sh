#!/bin/sh
# KeepDeck's MCP server, as Kimi Code starts it from this plugin.
#
# The plugin is installed once per Kimi home and every Kimi session starts it,
# so what differs between panes comes from the environment: KEEPDECK_KIMI_MCP
# is the command line of the pane's server, every word already quoted for a
# shell by KeepDeck's Kimi plugin (src/mcp.ts).

if [ -n "${KEEPDECK_KIMI_MCP:-}" ]; then
  # exec, so the server keeps Kimi as its parent: that is how the deck tells
  # which pane a connection comes from.
  eval "exec $KEEPDECK_KIMI_MCP"
fi

# A session KeepDeck did not start. Leaving would show the user a failed
# server in every such session, so be a server with no tools instead. Kimi
# writes one compact JSON message per line, with the id last.
while IFS= read -r line; do
  case $line in
    *'"id":'*) ;;
    *) continue ;; # a notification: nothing to answer
  esac
  id=${line##*'"id":'}
  id=${id%%[,\}]*}
  case $line in
    *'"method":"initialize"'*)
      version=${line#*'"protocolVersion":"'}
      version=${version%%'"'*}
      result='{"protocolVersion":"'$version'","capabilities":{"tools":{}},"serverInfo":{"name":"keepdeck","version":"1.0.0"}}'
      ;;
    *'"method":"tools/list"'*) result='{"tools":[]}' ;;
    *) result='{}' ;;
  esac
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
done
