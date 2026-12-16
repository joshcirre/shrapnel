// The module and program are trusted installation assets. The Wasm instance
// has no imports and no durable slots. A new instance can answer each step.
export function shrapnelHost(wasm) {
  const module = wasm instanceof WebAssembly.Module ? wasm : new WebAssembly.Module(wasm);
  if (WebAssembly.Module.imports(module).length) throw new Error('Unexpected host imports.');
  const api = new WebAssembly.Instance(module).exports;
  if (api.shrapnel_host_v1?.() !== 1) throw new Error('Build the host with ./shr host-runtime.');
  const encoder = new TextEncoder();
  const decoder = new TextDecoder('utf-8', { fatal: true });
  function call(op, input) {
    const data = encoder.encode(JSON.stringify(input));
    const offset = api.input(data.length);
    if (!offset) throw new Error('Host request is too large.');
    new Uint8Array(api.memory.buffer, offset, data.length).set(data);
    const length = api.invoke(op);
    const result = JSON.parse(decoder.decode(new Uint8Array(api.memory.buffer, api.output(), length)));
    if (result.error) throw new Error(result.error);
    if (result.committed !== false) throw new Error('Unexpected host result.');
    return result;
  }
  return {
    start(source, action, args) {
      return call(8, { op: 'start', source, action, args });
    },
    inspect({ checkpoint, digest }, through) {
      return call(7, { checkpoint, digest, through });
    },
    resume({ checkpoint, digest }, request, value, through) {
      return call(8, { op: 'resume', checkpoint, digest, through, request, value });
    },
  };
}
