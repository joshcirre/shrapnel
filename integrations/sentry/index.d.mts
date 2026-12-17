/** 32 lowercase hex digits, e.g. a Sentry event ID or a Shrapnel run ID. */
export type Hex32 = string;
/** 64 lowercase hex digits: a SHA-256 checkpoint digest. */
export type Sha256Hex = string;

/** The scope methods this adapter uses. A `@sentry/node` `Scope` fits. */
export interface TaggableScope {
  setTag(key: string, value: string): unknown;
  getScopeData(): { tags?: Record<string, unknown> };
}

export interface EventRef {
  readonly eventId: Hex32;
  readonly runId: Hex32;
}

/** What `captureLocalException` returns. `readEventRef` accepts it. */
export interface LocalEventProjection {
  readonly event_id: Hex32;
  readonly level: 'error';
  readonly tags: { readonly 'shrapnel.run': Hex32 };
}

/** The host's trusted assignment for one event and run. */
export type CheckpointAssignment = EventRef & {
  /** Trusted payload digest returned by save-run. */
  digest: Sha256Hex;
} & (
  | { checkpoint: string }
  | { checkpoint: Uint8Array; fileDigest: Sha256Hex }
);

export interface ResolvedCheckpoint {
  readonly eventId: Hex32;
  readonly runId: Hex32;
  /** Bytes are checked against fileDigest. Both forms still require runtime verification. */
  readonly checkpoint: string | Uint8Array;
  readonly digest: Sha256Hex;
}

/** Return the assignment, or deny by returning null/undefined/false or throwing. */
export type Authorize = (ref: Readonly<EventRef>) => Promise<CheckpointAssignment | null | undefined | false>;

export interface CaptureOptions {
  /** Receives the serialized envelope a network transport would have sent. */
  onEnvelope?: (envelope: string) => void;
}

export function linkCheckpoint<S extends TaggableScope>(scope: S, runId: Hex32): S;
export function readEventRef(event: unknown): EventRef;
export function captureLocalException(error: Error, runId: Hex32, options?: CaptureOptions): Promise<LocalEventProjection>;
export function resolveCheckpoint(event: unknown, authorize: Authorize): Promise<ResolvedCheckpoint>;
