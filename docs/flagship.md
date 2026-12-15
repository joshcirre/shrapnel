# Flagship proposal · Fire Drill

**Send a teammate a playable incident in one file. Let them take over at the moment you had to make a decision.**

Start with a real job. A staff engineer wants to teach the next on-call rotation why a plausible response made an incident worse. Today they can share a timeline and explain what the team learned. Fire Drill would let the next engineer experience the choice, inspect the consequences, and compare their response with Junior’s from the same evidence.

The incident file is the product people should want to share. Someone receiving it should be able to play without knowing Shrapnel, creating a cloud account, connecting a production service or buying model credits.

## The first five minutes

1. Open a checkout incident. Orders are timing out. A customer posted a screen recording and the trace shows a slow payment authorization after a token refresh. The production environment is fictional.
2. At the first checkpoint, choose a next investigation. Look at the queue or check provider receipts. A colleague can fork this moment and make a different choice. Keep later evidence hidden until the appropriate step.
3. The provider accepted some requests for which the application never received a response. The player can retry, reconcile by operation ID, or hold ambiguous requests for review. A simulated provider ledger records what happened to each customer.
4. Introduce a second event. Someone resolves an order while Junior’s proposed repair is awaiting approval. The reviewer sees which commands are still valid and which need a fresh decision.
5. In the debrief, compare missed orders, duplicate operations, stale writes, unresolved outcomes and unnecessary calls. Click a difference to see the exact evidence and action that produced it. Let the engineer send a colleague the same exercise at that point.

The best launch demonstration is two identical app snapshots followed by different outcomes at the simulated receiver. An unconditional retry helps one customer and duplicates the other customer’s operation. A replay that presents both outcomes as safe should fail the exercise.

## What works today

Run `./rehearse --port 7312`. [Dispatch](../apps/dispatch.shr) gives two possible owners for the same incident. They are scripted alternatives. A recorded suggestion, a typed local provider and a fresh approval produce a proposed chat message. The owner can change while review is pending. The project’s [portability test](../tests/portable.sh) moves a paused workflow to a network-disabled Docker container and verifies the result on the original host.

Today a fork can replay earlier replies or branch before them. Typed answers, version checks, proposal dependencies and atomic application work. External operations stop at recorded intents. The current browser has lists, forms, runs and per-branch review. Fire Drill still needs a scenario runtime for evidence reveal, receiver behavior, comparison across branches, a scoring rubric, and a player that can open a case without the development toolchain. The SQLite file is readable by its owner, so hidden answers cannot be treated as secure benchmark material.

## Why start here

| Candidate | Who comes back | First difficult dependency | Decision |
| --- | --- | --- | --- |
| Fire Drill | On-call leads, instructors and agent builders | Writing a good second scenario cheaply | Lead with this. Every exercise needs branching, replay and an explanation of consequences. |
| PR readiness assistant | Maintainers babysitting checks | Authoritative live state and conditional writes | Keep as an integration test. [Junior already has a focused proposal](https://github.com/getsentry/junior/issues/5446) for deterministic readiness. |
| General agent debugger | Agent runtime authors | Instrumenting arbitrary applications | Revisit after two external teams supply workflows. [LangGraph](https://docs.langchain.com/oss/python/langgraph/use-time-travel) already offers checkpoint forks. |
| Full Junior rebuild | Junior contributors | Compatibility with integrations, identities and approvals | Let Junior be a player first. It [already forks conversation history](https://github.com/getsentry/junior/issues/5190). |

Incident exercises and agent evaluations have strong prior art. [AIOpsLab](https://github.com/microsoft/AIOpsLab) provides an environment for evaluating agents on operational tasks, and [τ-bench](https://github.com/sierra-research/tau2-bench) simulates interactions with users and tools. The bet to validate is the combination of an offline handoff, a person and an agent playing the same decision, and a debrief grounded in the application state that actually changed.

For Sentry, a trace could link to an explicitly authored, sanitized exercise. [Agent tracing](https://sentry.io/changelog/agent-tracing-is-now-ga/) can connect proposed tool calls to the original investigation. A trace alone cannot recover a provider’s missing receipt or reconstruct the full database. [Sentry Labs](https://labs.sentry.dev/) already lists tools for replaying API calls and running evals. Reuse those where appropriate. Public project lists cannot establish what internal teams have planned.

## A decision test

Build two complete exercises before investing in importers or a hosted service. Use the checkout case and a PR status case inspired by [Junior #5524](https://github.com/getsentry/junior/issues/5524). In the second, a child task’s last report says a PR is still open while a delayed event would show it merged. Give the player a live-state lookup in the simulator. Reward an explicit uncertainty statement when the lookup is unavailable.

- **Portability.** A second engineer opens each case offline with one compatible executable and one workspace, without a checkout or credentials. No preview can send a real message.
- **Fair comparison.** Run the same observation and action interface through a person, a scripted baseline and one Junior adapter. Keep hidden state out of the exposed tools. Score externally observed results and track both errors and useful completions. Replaying recorded answers must reproduce the same result.
- **Demand.** Invite ten engineers. Aim for at least five starting a second case without prompting. Track whether someone shares a checkpoint with a colleague.
- **Authoring.** Give a separate engineer the example, the language guide and one incident outline. Aim for a third case in a day without a Rust runtime change. If every case needs a custom simulator, narrow the product to the most reusable failure family.

These are proposed gates. No adoption study, human scoring trial or live Junior evaluation has been run. If developers only want the run inspector, the fallback is a smaller tool that compares two agent decisions and exports a reproducible regression test.
