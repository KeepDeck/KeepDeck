# Publishing the KeepDeck OAuth client

The [native MCP adapter](../../../crates/mcp/impl/src/infrastructure/oauth/mod.rs) identifies this public client by its HTTPS metadata URL when the provider advertises client ID metadata documents. For a provider that advertises only dynamic registration, KeepDeck registers the loopback redirect at sign-in.

The app repository contains the payload. Publishing the website is a separate operation. Place [client.json](client.json) at `oauth/client.json` in the root of the KeepDeck website. Its public URL must exactly match `client_id`. Serve the file directly with status 200 and media type `application/json`. Exclude this path from redirects, website fallbacks and interactive challenges. The document is public and contains no credentials.

The callback binds an ephemeral port on IPv4 loopback before opening the browser. The document fixes the host and path. The provider needs to match the actual port according to [RFC 8252 §7.3](https://www.rfc-editor.org/rfc/rfc8252#section-7.3). A provider enforcing literal port equality needs a separate compatibility decision.

## Verification

Run this from the app repository after the website change. It checks the public response without opening a user session.

```sh
python3 - <<'PY'
import json
from pathlib import Path
from urllib.request import Request, urlopen
document = json.loads(Path("docs/dev/oauth/client.json").read_text())
request = Request(document["client_id"], headers={
    "User-Agent": "KeepDeck-CIMD-Check/1.0", "Accept": "application/json",
})
with urlopen(request, timeout=10) as response:
    assert response.status == 200 and response.url == document["client_id"]
    assert response.headers.get_content_type() == "application/json"
    assert json.load(response) == document
PY
```

With a dedicated test account and a separate installation, open **MCP servers**, choose **New** in a test workspace and select **Remote endpoint**. For ElevenLabs use `https://api.elevenlabs.io/v1/mcp`. Select **Browser sign-in** and check the proposed permissions. Limit access to a scope you can test. Confirm the provider accepts the actual loopback port, sign in, create the server and verify discovery in a newly opened pane. Sign out and save, then verify the pane loses access. The local Rust fixtures cover both registration modes without a public deployment. They cannot establish that a specific provider accepts the published document.
