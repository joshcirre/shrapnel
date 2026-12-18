// The interpreter imports no system APIs. Use one identical module in
// Node, a Worker, a browser and an offline export.
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {homedir} from 'node:os';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';

const cwd = fileURLToPath(new URL('../..', import.meta.url));
const target = join(cwd, 'target/realtime');
const cargo = process.env.CARGO_HOME || join(homedir(), '.cargo');
const flags = ['--remap-path-prefix=' + cargo + '=/cargo', '--remap-path-prefix=' + cwd + '=/shrapnel'];
const res = spawnSync(
  'cargo',
  [
    'build',
    '--locked',
    '--profile',
    'web',
    '--lib',
    '--no-default-features',
    '--features',
    'realtime',
    '--target',
    'wasm32-unknown-unknown',
    '--target-dir',
    target,
  ],
  {
    cwd,
    stdio: 'inherit',
    env: {...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join('\x1f')},
  }
);
if (res.error) throw res.error;
if (res.status !== 0) process.exit(res.status || 1);
const out = join(target, 'wasm32-unknown-unknown/web/shrapnel.wasm');
const module = new WebAssembly.Module(readFileSync(out));
if (
  WebAssembly.Module.imports(module).length ||
  new WebAssembly.Instance(module).exports.shrapnel_realtime_v1?.() !== 1
)
  throw Error('Expected the isolated realtime target');
console.log(out);
