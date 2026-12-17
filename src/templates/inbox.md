# Review a ticket assignment

```sh
frag check
frag test --affected
frag blast inbox
frag dev
```

Open the loopback URL printed by the CLI. Switch to the demo agent and propose assigning a ticket. Switch back to a reviewer, change that ticket and check whether the proposal is still valid. Ctrl+C stops the local server.

In `app.shr`, the `route` spark updates a ticket. The page shows each row and two drills check how the agent and reviewer interact. Example tickets come from `app.seed.json`. To inspect the same choices from an agent, run `frag play --agent --brief`. To make a standalone player, run `frag pack --out inbox.html`.

The local demo simulates participants. Use fictional data. An exported HTML file includes the program and seed.
