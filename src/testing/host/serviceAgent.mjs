// The service knows only a generation password. Only the terminal imports
// the harness's MCP client, after the service has accepted the connection.
import { createServer } from "node:http";

const [mode, endpoint] = process.argv.slice(2);
const password = process.env.FIXTURE_PASSWORD;
if (mode === "serve") {
  if (!password || process.env.KEEPDECK_BRIDGE) throw new Error("Invalid service environment");
  const server = createServer((request, response) => {
    if (request.headers.authorization !== `Bearer ${password}`) return response.writeHead(403).end();
    response.end(String(process.pid));
  });
  server.listen(0, "127.0.0.1", () => {
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("Missing TCP address");
    console.log(JSON.stringify({ url: `http://127.0.0.1:${address.port}` }));
  });
  process.stdin.on("end", () => server.close()).resume();
} else {
  if (mode === "--connect") {
    if (!password || !endpoint || !/^http:\/\/127\.0\.0\.1:\d+$/.test(endpoint)) throw new Error("Missing local service");
    const denied = await fetch(endpoint, { redirect: "error" });
    if (denied.status !== 403) throw new Error("Service accepted an anonymous client");
    const response = await fetch(endpoint, { headers: { authorization: `Bearer ${password}` }, redirect: "error" });
    if (!response.ok) throw new Error("Connection refused");
    console.log("connected to pid", await response.text());
  } else if (mode === "--target") {
    // Observe the supplied target without making an external connection.
    if (password) throw new Error("Unexpected local password");
    console.log("explicit target", endpoint);
  } else if (mode === "--direct") {
    if (password) throw new Error("Unexpected local password");
  } else throw new Error("Missing connection mode");
  await import("./stubAgent.mjs");
}
