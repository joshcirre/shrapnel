// Exercise the Gluevy app's default engine through its real dashboard API.
// The viewer identities, clock tool and model provider come from Junior's test harness.
import { readFileSync } from "node:fs";
import { expect, it } from "vitest";
import { acceptedThreadMessageSchema } from "@/threads/schema/create";
import { threadEventPageSchema, type ThreadEventPage } from "@/threads/schema/thread";
import { createEngineFixture, OTHER_WEB_VIEWER_EMAIL } from "../../fixtures/engine";
import { useSentryCapture } from "../../fixtures/sentry";
import { shrapnelHost } from "./shrapnel/host.mjs";

const sentry = useSentryCapture();

// For this scenario accept exactly one completed clock read in one failed Turn.
// A redacted report can contain lifecycle rows. Only full, unpaginated history qualifies.
function decision(page: ThreadEventPage, id: string) {
  if (page.eventHistory.status !== "available" || page.nextCursor || page.previousCursor) return;
  const terminals = page.events.filter(
    ({ data }) => data.type === "turn_lifecycle" && data.state === "failed" && data.eventId === id,
  );
  const end = terminals[0];
  if (
    terminals.length !== 1 ||
    !end ||
    end.data.type !== "turn_lifecycle" ||
    end.data.state !== "failed" ||
    end.data.failureCode !== "model_execution_failed"
  )
    return;
  const turnId = end.data.turnId;
  const starts = page.events.filter(
    ({ data }) =>
      data.type === "turn_lifecycle" && data.state === "started" && data.turnId === turnId,
  );
  const start = starts[0];
  if (starts.length !== 1 || !start || start.seq >= end.seq) return;
  const window = page.events.filter((e) => start.seq < e.seq && e.seq < end.seq);
  if (window.some((e) => e.data.type === "turn_lifecycle")) return;
  const calls = window.flatMap((e) =>
    e.data.type === "tool_calls" ? e.data.calls.map((call) => ({ seq: e.seq, call })) : [],
  );
  // The assistant's request and the execution start both appear as "running".
  // Match the receipt by its start sequence, not by the closest preceding row.
  const [first, second, receipt] = calls;
  if (
    calls.length !== 3 ||
    !first ||
    !second ||
    !receipt ||
    first.seq >= second.seq ||
    second.seq >= receipt.seq ||
    receipt.call.status !== "completed" ||
    !receipt.call.toolCallId ||
    receipt.call.name !== "systemTime"
  )
    return;
  const startsForCall = [first, second];
  if (!startsForCall.some(({ seq }) => seq === receipt.call.startedSeq)) return;
  if (
    !startsForCall.every(
      ({ seq, call }) =>
        call.status === "running" &&
        call.startedSeq === seq &&
        call.toolCallId === receipt.call.toolCallId &&
        call.name === receipt.call.name,
    )
  )
    return;
  return { calls: [{ slot: 0, results: 1 }] };
}

it(
  "replays only the authorized private dashboard failure on Gluevy's default main engine",
  { timeout: 90000 },
  async () => {
    const fixture = await createEngineFixture({ engine: "main" });
    fixture.model.reply(
      {
        text: "",
        toolCalls: [{ name: "systemTime", arguments: { timezone: "UTC" }, id: "read-1" }],
      },
      { text: "", error: { status: 400, message: "test refusal" } },
      "Acknowledged.",
    );
    const owner = "alice@example.com";
    const { threadId } = acceptedThreadMessageSchema.parse(
      await (
        await fixture.dashboardRequest(owner, "/api/threads", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({
            idempotencyKey: "private-time",
            message: "What time is it?",
            visibility: "private",
          }),
        })
      ).json(),
    );
    await fixture.drain();
    const load = async (viewer: string) =>
      threadEventPageSchema.parse(
        await (
          await fixture.dashboardRequest(
            viewer,
            "/api/threads/" + threadId + "/events?event=0&limit=50",
          )
        ).json(),
      );
    const page = await load(owner);
    const failed = page.events.find(
      (e) => e.data.type === "turn_lifecycle" && e.data.state === "failed",
    );
    if (
      failed?.data.type !== "turn_lifecycle" ||
      failed.data.state !== "failed" ||
      !failed.data.eventId
    )
      throw new Error("No failure event");
    const id = failed.data.eventId;
    await sentry.client().flush(2000);
    expect(sentry.events.some((event) => event.event_id === id)).toBe(true);
    const input = decision(page, id);
    expect(input).toEqual({ calls: [{ slot: 0, results: 1 }] });
    expect(decision(page, "0".repeat(32))).toBeUndefined();
    expect(decision({ ...page, nextCursor: "truncated" }, id)).toBeUndefined();
    expect(decision({ ...page, events: [...page.events, failed] }, id)).toBeUndefined();
    const tool = page.events.find((e) => e.data.type === "tool_calls");
    if (!tool) throw new Error("No tool history");
    expect(
      decision({ ...page, events: page.events.filter((e) => e !== tool) }, id),
    ).toBeUndefined();
    expect(decision({ ...page, events: [...page.events, tool] }, id)).toBeUndefined();
    const outsider = await load(OTHER_WEB_VIEWER_EMAIL);
    expect(outsider.eventHistory.status).toBe("redacted");
    expect(decision(outsider, id)).toBeUndefined();
    await fixture.webMessage({ conversationId: threadId, text: "Please acknowledge." });
    await fixture.drain();
    const restored = decision(await load(owner), id);
    expect(restored).toEqual(input);
    if (!restored) throw new Error("The historical read was lost");
    const before = fixture.model.agentPrompts().length;
    const host = shrapnelHost(readFileSync(process.env["SHRAPNEL_WASM"]!));
    const policy = readFileSync(process.env["SHRAPNEL_TURN_SOURCE"]!, "utf8");
    expect(host.start(policy, "next", restored)).toMatchObject({
      committed: false,
      effects: [{ effect: "Next.prepareRequest", preview: true }],
    });
    expect(
      host.start(policy.replaceAll("call.results == 0", "call.results <= 1"), "next", restored),
    ).toMatchObject({
      committed: false,
      effects: [{ effect: "Next.checkTool", args: { slot: 0 }, preview: true }],
    });
    expect(fixture.model.agentPrompts()).toHaveLength(before);
  },
);
