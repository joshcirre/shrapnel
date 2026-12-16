# Review a ticket assignment

```sh
shrapnel test
shrapnel dev
```

Open the loopback URL printed by the CLI. Switch to the demo agent and propose assigning a ticket. Switch back to a reviewer, change that ticket and check whether the proposal is still valid. Ctrl+C stops the local server.

The program is in `app.shr`. Example tickets come from `app.seed.json`. To inspect the same choices from an agent, run `shrapnel play --agent --brief`. To make a standalone player, run `shrapnel pack --out inbox.html`.

The local demo simulates participants. Use fictional data. An exported HTML file includes the program and seed.
