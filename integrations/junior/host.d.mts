/** Trusted installation boundary. Inspect workflow-specific data with a schema. */
/** When a run happens, for a program that asks for the date or rolls dice. */
export type Clock = {
  /** What the clock on the wall says, as in 2026-07-31T14:05:00. */
  now: string;
  /** Where the dice begin. The same seed rolls the same. */
  seed?: number;
};
export type Saved = { checkpoint: Record<string, unknown> & { digest: string }; digest: string };
type Frame = {
  committed: false;
  workspace: string;
  wait?: unknown;
  effects?: unknown[];
  checkpoint?: Saved['checkpoint'];
};
export function shrapnelHost(wasm: Uint8Array | WebAssembly.Module): {
  /** Pass a clock exactly when the program asks for the date. A saved run keeps it. */
  start(source: string, action: string, args: object, seed?: string, clock?: Clock): Frame;
  inspect(
    saved: Saved,
    through?: number
  ): Frame & { verified: true; available: number; reused: number; source_digest: string };
  resume(saved: Saved, request: unknown, value: unknown, through?: number): Frame;
  /** Wasm operation 9. Inspect the result with a workflow-specific schema. */
  compare(saved: Saved, candidate: string): Comparison;
};
export type Effect = { effect: string; args: Record<string, unknown>; preview?: boolean };
export type Observation = {
  table: string;
  id: number;
  version: number | null;
  /** Null for a row that was not there. */
  before: Record<string, unknown> | null;
  /** Null for a row that is deleted. */
  after: Record<string, unknown> | null;
};
export type Side = {
  source_digest: string;
  wait: unknown;
  effects: Effect[];
  /** Writes present at the review, before projecting the approval. */
  pending_records: Observation[];
  /** All writes relative to the saved state, with approval projected. */
  records: Observation[];
};
export type Comparison = {
  verified: true;
  committed: false;
  digest: string;
  reused: number;
  matches: boolean;
  original: Side;
  candidate: Side;
};
