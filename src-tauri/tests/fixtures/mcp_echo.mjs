// A tiny MCP server for tests.
import { createInterface } from "node:readline";
const send = (m) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...m }) + "\n");
let ponged = false;
createInterface({ input: process.stdin }).on("line", (line) => {
  const m = JSON.parse(line);
  if (m.id === "ping-1") ponged = true;
  const reply = (result) => send({ id: m.id, result });
  if (m.method === "initialize") {
    reply({ protocolVersion: m.params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "echo", version: "1" } });
    send({ id: "ping-1", method: "ping" });
  } else if (m.method === "tools/list") {
    const tool = (name) => ({ name, description: name, inputSchema: { type: "object", properties: { text: { type: "string" } } } });
    reply(m.params.cursor ? { tools: [tool("fail")] } : { tools: [tool("echo")], nextCursor: "2" });
  } else if (m.method === "tools/call") {
    if (!ponged) return send({ id: m.id, error: { code: 1, message: "no pong" } });
    const failed = m.params.name === "fail";
    reply({ isError: failed, content: [{ type: "text", text: failed ? "сломалось" : m.params.arguments.text }] });
  }
});
