// Run with Node. See README for the optional compiled wasm smoke test.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const listeners = new Map();
const contexts = [];
let initialState = "suspended";
class FakeContext {
    constructor() {
        this.currentTime = 0;
        this.state = initialState;
        this.destination = {};
        this.queue = [];
        contexts.push(this);
    }
    async resume() { this.state = "running"; }
    async close() { this.state = "closed"; }
    createBuffer(channels, frames, rate) {
        assert.equal(channels, 2);
        const data = [new Float32Array(frames), new Float32Array(frames)];
        return { rate, data, getChannelData: i => data[i] };
    }
    createBufferSource() {
        const ctx = this;
        return {
            connect(dest) { assert.equal(dest, ctx.destination); },
            start(at) { ctx.queue.push({ at, ...this.buffer }); },
        };
    }
}

let plugin;
const host = {
    wasm_memory: new WebAssembly.Memory({ initial: 1 }),
    miniquad_add_plugin(p) { plugin = p; },
    document: { querySelector: () => ({ focus() {} }) },
    window: {
        addEventListener(event, fn) { listeners.set(event, fn); },
        removeEventListener(event, fn) {
            assert.equal(listeners.get(event), fn);
            listeners.delete(event);
        },
    },
};
if (process.argv[3]) {
    vm.runInNewContext(readFileSync(process.argv[3], "utf8"), host);
}
const script = readFileSync(new URL("../js/kestrel_audio.js", import.meta.url), "utf8");
vm.runInNewContext(script, host);
const env = host.importObject?.env ?? {};
if (host.plugins) {
    host.register_plugins(host.plugins);
    plugin = host.plugins[0];
} else {
    plugin.register_plugin({ env });
}
const { kestrel_audio_open: open, kestrel_audio_ready: ready,
    kestrel_audio_write: write, kestrel_audio_close: close } = env;
assert.equal(open(48000), 0);
host.AudioContext = FakeContext;
const id = open(48000);
const ctx = contexts[0];
assert.equal(ready(id), 0);
listeners.get("pointerdown")();
assert.equal(ready(id), 1);
const pcm = new Float32Array(host.wasm_memory.buffer, 8, 4);
pcm.set([0.5, -1, 0.25, -0.125]);
assert.equal(write(id, 8, 2), 1);
pcm.fill(0);
assert.deepEqual(Array.from(ctx.queue[0].data[0]), [0.5, 0.25]);
assert.deepEqual(Array.from(ctx.queue[0].data[1]), [-1, -0.125]);
host.wasm_memory.grow(1);
assert.equal(write(id, 16, 2400), 1);
assert.equal(ctx.queue[1].at, ctx.queue[0].at + 2 / 48000);
assert.equal(ready(id), 0);
ctx.currentTime = 1;
assert.equal(ready(id), 1);
assert.equal(write(id, 8, 1), 1);
assert.ok(ctx.queue[2].at > ctx.currentTime);
close(id);
assert.equal(ctx.state, "closed");
assert.equal(ready(id), -1);
assert.equal(listeners.size, 0);

if (process.argv[2]) {
    initialState = "running";
    const wasm = readFileSync(process.argv[2]);
    const { instance } = await WebAssembly.instantiate(wasm, { env });
    host.wasm_memory = instance.exports.memory;
    host.wasm_exports = instance.exports;
    host.init_plugins?.(host.plugins);
    assert.equal(instance.exports[plugin.name + "_crate_version"](), plugin.version);
    instance.exports.main();
    const output = contexts[1];
    assert.equal(output.state, "closed");
    assert.ok(output.queue.length > 0 && output.queue.length <= 4);
    for (const block of output.queue) {
        assert.equal(block.rate, 48000);
        assert.ok(block.data.every(c => c.length === 600 && c.every(s => s === 0)));
    }
    assert.equal(listeners.size, 0);
}
console.log("Kestrel Web Audio checks passed");
