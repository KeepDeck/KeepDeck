#!/bin/sh
# KeepDeck's MCP servers, as Kimi Code starts them from this plugin: its own
# (keepdeck) and the user's library as one (library).
#
# The plugin is installed once per Kimi home and every Kimi session starts it,
# so what differs between panes comes from the environment: a variable per
# server holds its command line in this pane, every word already quoted for a
# shell by KeepDeck's Kimi plugin (src/mcp.ts).

server=$1
case $server in
  library) run=${KEEPDECK_KIMI_LIBRARY:-} ;;
  *) run=${KEEPDECK_KIMI_MCP:-} ;;
esac

if [ -n "$run" ]; then
  # exec, so the server keeps Kimi as its parent: that is how the deck tells
  # which pane a connection comes from.
  eval "exec $run"
fi

# A session KeepDeck did not start, or a pane with no such server. Leaving
# would show the user a failed server in every such session, so be a server
# with no tools instead. Kimi writes one compact JSON message per line, with the id last.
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
      result='{"protocolVersion":"'$version'","capabilities":{"tools":{}},"serverInfo":{"name":"'$server'","version":"1.1.0"}}'
      ;;
    *'"method":"tools/list"'*) result='{"tools":[]}' ;;
    *) result='{}' ;;
  esac
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
done
