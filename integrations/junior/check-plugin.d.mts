import type {
  PluginRegistration,
  PluginToolExecuteOptions,
  ToolRegistrationHookContext,
} from '@sentry/junior-plugin-api';
import type { Saved } from './host.mjs';

export type Target = { repository: string; revision: string; run: number };
export type Assignment = {
  tenant: string;
  principal: string;
  target: Target;
  recording?: Saved;
};

export type CheckOptions = {
  wasm: Uint8Array | WebAssembly.Module;
  source: string;
  previousSources?: string[];
  retentionMs?: number;
  authorize(ctx: ToolRegistrationHookContext, signal?: AbortSignal): Promise<Assignment | undefined>;
};

type Experiment = 'Isolate' | 'TraceTiming' | 'CompareParent';
type Review = {
  target: Target;
  name: string;
  outcome: 'failure' | 'timed_out';
  location: string;
  comparison: string;
  limited: boolean;
  experiment: Experiment;
  next: string;
};
type Result = { status: 'awaiting_review'; review: Review; original?: Review; reused: number };
type Execute<Args> = (
  input: Args,
  options: PluginToolExecuteOptions,
  ctx: ToolRegistrationHookContext
) => Promise<Result>;
export function checkService(options: CheckOptions): {
  checkpoint(ctx: ToolRegistrationHookContext): Promise<Saved | undefined>;
  investigate: Execute<Record<string, never>>;
  replay: Execute<{ instead?: Experiment }>;
};
export function shrapnelCheckPlugin(options: CheckOptions): PluginRegistration;
