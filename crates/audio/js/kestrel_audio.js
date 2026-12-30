// Classic miniquad plugin. Include after gl.js and before load(...).
(() => {
    "use strict";
    const outputs = new Map();
    let serial = 0;
    const gestures = ["pointerdown", "keydown", "touchend"];

    function open(rate) {
        const Audio = globalThis.AudioContext || globalThis.webkitAudioContext;
        if (!Audio) return 0;
        try {
            const ctx = new Audio({ latencyHint: "interactive" });
            const resume = () => {
                if (ctx.state !== "running" && ctx.state !== "closed") {
                    ctx.resume().catch(() => {}); // A later gesture can retry.
                }
            };
            for (const event of gestures) window.addEventListener(event, resume, true);
            const id = ++serial;
            outputs.set(id, { ctx, resume, rate, end: 0 });
            return id;
        } catch {
            return 0;
        }
    }

    function ready(id) {
        const out = outputs.get(id);
        if (!out || out.ctx.state === "closed") return -1;
        if (out.ctx.state !== "running") return 0;
        return Number(out.end - out.ctx.currentTime < 0.04);
    }

    function write(id, ptr, frames) {
        const out = outputs.get(id);
        if (!out) return 0;
        try {
            const { ctx, rate } = out;
            // Recreate the view in case wasm memory grew between blocks.
            const pcm = new Float32Array(wasm_memory.buffer, ptr >>> 0, frames * 2);
            const buffer = ctx.createBuffer(2, frames, rate);
            const left = buffer.getChannelData(0);
            const right = buffer.getChannelData(1);
            for (let i = 0; i < frames; i++) {
                left[i] = pcm[2 * i];
                right[i] = pcm[2 * i + 1];
            }
            const node = ctx.createBufferSource();
            node.buffer = buffer;
            node.connect(ctx.destination);
            const now = ctx.currentTime;
            const start = out.end > now ? out.end : now + 0.004;
            node.start(start);
            out.end = start + frames / rate;
            return 1;
        } catch {
            return 0;
        }
    }

    function close(id) {
        const out = outputs.get(id);
        if (!out) return;
        outputs.delete(id);
        for (const event of gestures) window.removeEventListener(event, out.resume, true);
        if (out.ctx.state !== "closed") out.ctx.close().catch(() => {});
    }

    miniquad_add_plugin({
        name: "kestrel_audio",
        version: 1,
        register_plugin({ env }) {
            Object.assign(env, {
                kestrel_audio_open: open,
                kestrel_audio_ready: ready,
                kestrel_audio_write: write,
                kestrel_audio_close: close,
            });
        },
    });
})();
