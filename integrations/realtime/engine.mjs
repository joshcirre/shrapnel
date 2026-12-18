// No browser or platform dependencies. A room, an offline copy and an
// agent each own an isolated instance of the same Shrapnel interpreter.
const encode = new TextEncoder(),
  decode = new TextDecoder();
export function timeline(module, app) {
  const vm = new WebAssembly.Instance(module).exports;
  if (vm.shrapnel_realtime_v1?.() !== 1) throw Error('Use the Shrapnel realtime target');
  function call(op, value) {
    const b = encode.encode(JSON.stringify(value));
    const ptr = vm.input(b.length);
    if (!ptr) throw RangeError('Request too large');
    new Uint8Array(vm.memory.buffer, ptr, b.length).set(b);
    const size = vm.invoke(op);
    const result = JSON.parse(decode.decode(new Uint8Array(vm.memory.buffer, vm.output(), size)));
    if (result.error) throw Error(result.error);
    return result;
  }
  const {frame, run} = call(10, app);
  let current = frame;
  return Object.freeze({
    get frame() {
      return current;
    },
    fingerprint: run.fingerprint,
    append(input) {
      return (current = call(11, input));
    },
    restore(run) {
      return (current = call(12, run));
    },
    seek(ms) {
      return call(13, ms);
    },
    fork(edit) {
      return call(14, edit);
    },
    exportRun() {
      return call(15, {});
    },
  });
}

// Discard any authority that was not assigned by the host.
export function asInput({args: {player, ms, ...fields}}) {
  return {player, ms, fields};
}
