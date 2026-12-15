# Shrapnel for MCP

This optional stdio server exposes three tools through the [official MCP TypeScript SDK](https://github.com/modelcontextprotocol/typescript-sdk). It uses the same [agent client](../junior/room.mjs) as Junior.

## Try a local drill

From the repository root, run `npm ci --prefix integrations/mcp` with Node 22 or newer. Start `./fire-drill live` in a terminal. Open the [reviewer](http://127.0.0.1:7316/). Register a stdio server in your MCP client using the absolute path to this checkout's server file.

```json
{
  "mcpServers": {
    "shrapnel": {
      "command": "node",
      "args": ["/absolute/path/to/shrapnel/integrations/mcp/server.mjs", "--demo"]
    }
  }
}
```

Ask the agent to investigate the export incident, count affected customer accounts, and propose a short update with a follow-up in ten minutes. While the draft is pending, receive a late batch as the reviewer. Ask the agent to observe again and correct its draft. Only the reviewer can commit the decision.

- `shrapnel_observe({})` returns a checkpoint, visible evidence, current choices with field types and defaults, reviews, recent history and metrics.
- `shrapnel_preview` takes the same input as `shrapnel_propose`. It shows metric changes and declared effect previews without creating or replacing a draft.
- `shrapnel_propose({"at":0,"choice":1,"fields":{"customers":2,"minutes":10,"message":"Investigating CSV export failures for two customers."}})` submits a draft on a fresh main room. Always use the checkpoint you actually observed. The same request recovers its prior receipt.

## Connect a keyed host

Omit `--demo`. Configure `SHRAPNEL_URL` as the trusted HTTPS origin, `SHRAPNEL_ROOM` as the room name (defaults to `main`), and `SHRAPNEL_AGENT_KEY` as the key belonging to one agent. Inject credentials through the host's secret mechanism. Keep the full membership list out of the model process. The host rejects requests made with a reviewer key. The model has no tool for selecting a host, path, credential or role.

The [shared room guide](../../docs/sessions.md) covers replay, review and session bounds. Use fictional evidence. Everything submitted in a draft can appear in review and in the journal.

Run `cargo build --locked` and `npm test --prefix integrations/mcp` from the repository root to exercise the SDK client, stdio server, native host and real application together. These tests require no external service or model.
