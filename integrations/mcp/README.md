# Shrapnel for MCP

This optional stdio server uses the [official MCP TypeScript SDK](https://github.com/modelcontextprotocol/typescript-sdk). Choose one saved repair or a live room when starting the server.

## Inspect a saved repair

[Build the recovery fixture](../../docs/browser.md#publish-one-interrupted-workflow) from the repository root and install the server with `npm ci --prefix integrations/mcp`. Give your MCP client this command, with absolute paths for the script and file if the client starts elsewhere.

~~~sh
node integrations/mcp/server.mjs --recover target/recovery-site/example.shrun \
  b41a222e39f35241f4f0341d7668a60d23ff129e705a39f05783b9cb62082ca2
~~~

The only tool is `shrapnel_inspect`. Request `{"through":0}` to see the failing test, `{"through":1}` for the recorded diagnosis or `{}` for the latest saved step. On this recording that includes the exact proposed edit. No model or running room is required. It cannot approve, run tests, change the checkpoint or open other files.

The operator supplies a trusted [Junior repair](../../apps/repair.shr) and its independently saved digest. Set `SHR_PLAYBACK_WASM` to choose a trusted playback interpreter. The default is `target/site-runtime/wasm32-unknown-unknown/web/shrapnel.wasm`. Returned model and file text is data. Only select a recording the client may read.

## Try a local drill

From the repository root, run `npm ci --prefix integrations/mcp` with Node 22 or newer. Start `./frag --app tests/fixtures/fire-drill/live.shr serve --demo` in a terminal. Open the [reviewer](http://127.0.0.1:7316/). Register a stdio server in your MCP client using the absolute path to this checkout's server file.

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

- `shrapnel_observe({})` returns a checkpoint, visible evidence, current choices with field types and defaults, reviews, recent history and metrics. A field also says if it can stay empty, if it is an amount, and which rows it can be. The tool's description says how to write each kind.
- `shrapnel_preview` takes the same input as `shrapnel_propose`. It shows metric changes, declared effect previews and what the app would say to whoever approves it, without creating or replacing a draft.
- `shrapnel_propose({"at":0,"choice":1,"fields":{"customers":2,"minutes":10,"message":"Investigating CSV export failures for two customers."}})` submits a draft on a fresh main room. Always use the checkpoint you actually observed. The same request recovers its prior receipt.

## Connect a keyed host

Omit `--demo`. Configure `SHRAPNEL_URL` as the trusted HTTPS origin, `SHRAPNEL_ROOM` as the room name (defaults to `main`), and `SHRAPNEL_AGENT_KEY` as the key belonging to one agent. Inject credentials through the host's secret mechanism. Keep the full membership list out of the model process. The host rejects requests made with a reviewer key. The model has no tool for selecting a host, path, credential or role.

The [shared room guide](../../docs/sessions.md) covers replay, review and session bounds. Use fictional evidence. Everything submitted in a draft can appear in review and in the journal.

Run `npm test --prefix integrations/mcp` from the repository root to exercise the SDK client, stdio server, native host and real application together. These tests require no external service or model.
