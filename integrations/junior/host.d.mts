/** Trusted installation boundary. Inspect workflow-specific data with a schema. */
export type Saved = { checkpoint: Record<string, unknown> & { digest: string }; digest: string };
type Frame = {
  committed: false;
  workspace: string;
  wait?: unknown;
  effects?: unknown[];
  checkpoint?: Saved['checkpoint'];
};
export function shrapnelHost(wasm: Uint8Array | WebAssembly.Module): {
  start(source: string, action: string, args: object): Frame;
  inspect(
    saved: Saved,
    through?: number
  ): Frame & { verified: true; available: number; reused: number; source_digest: string };
  resume(saved: Saved, request: unknown, value: unknown, through?: number): Frame;
};
