import type {
  PluginRegistration,
  PluginToolExecuteOptions,
  ToolRegistrationHookContext,
} from '@sentry/junior-plugin-api';
import type { Comparison, Saved, shrapnelHost } from './host.mjs';

/** Returned by the installation's trusted callback, never by tool input or a Sentry event. */
export type IncidentAssignment = {
  tenant: string;
  principal: string;
  /** 32 lowercase hex digits. */
  eventId: string;
  runId: string;
  /** Checkpoint object, or its JSON text or bytes. The runtime verifies it against `digest`. */
  checkpoint: Record<string, unknown> | string | Uint8Array;
  /** Independently pinned SHA-256 digests, 64 lowercase hex digits. */
  digest: string;
  sourceDigest: string;
  /** Candidate program text. Its SHA-256 must equal `candidateDigest`. */
  candidate: string;
  candidateDigest: string;
};

export type IncidentOptions = {
  wasm: Uint8Array | WebAssembly.Module;
  /** Called on every tool use. Return undefined or throw to deny. */
  authorize(
    ctx: ToolRegistrationHookContext,
    signal?: AbortSignal
  ): Promise<IncidentAssignment | undefined>;
};

export type Status = 'Captured' | 'Unpaid' | 'Unknown';
export type Decision = 'Charge' | 'Reconcile' | 'Hold';
export type IncidentSide = {
  id: number;
  cents: number;
  status: Status;
  decision: Decision;
  /** Sum of projected new charges only. */
  chargeCents: number;
};
export type IncidentComparison = {
  eventId: string;
  runId: string;
  digest: string;
  candidateDigest: string;
  reused: number;
  committed: false;
  original: IncidentSide;
  candidate: IncidentSide;
};

export class IncidentUnavailable extends Error {
  reason: 'incident_unavailable' | 'not_authorized' | 'invalid_assignment' | 'stale_candidate' | 'mismatch';
}

/** Internal host verification for already authorized or locally generated inputs. */
export function compareCheckout(
  host: Pick<ReturnType<typeof shrapnelHost>, 'inspect' | 'compare'>,
  assignment: Saved & Pick<IncidentAssignment, 'candidate' | 'candidateDigest' | 'sourceDigest'>,
  signal?: AbortSignal
): {result: Comparison; projection: Pick<IncidentComparison, 'original' | 'candidate' | 'reused'>};

export function incidentService(options: {
  host: Pick<ReturnType<typeof shrapnelHost>, 'inspect' | 'compare'>;
  authorize: IncidentOptions['authorize'];
}): {
  compare(
    input: Record<string, never>,
    options: PluginToolExecuteOptions,
    ctx: ToolRegistrationHookContext
  ): Promise<IncidentComparison>;
};

export function shrapnelIncidentPlugin(options: IncidentOptions): PluginRegistration;
export const incidentOutput: import('zod').ZodType<IncidentComparison>;
