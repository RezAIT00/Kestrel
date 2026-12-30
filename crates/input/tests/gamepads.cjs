// Run with node --test crates/input/tests/gamepads.cjs
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const source = fs.readFileSync(require.resolve("../gamepads.js"), "utf8");

function plugin(navigator) {
    const imports = { env: {} };
    vm.runInNewContext(source, {
        navigator,
        miniquad_add_plugin(plugin) { plugin.register_plugin(imports); }
    });
    return imports.env;
}

test("maps standard slots, holes, buttons, sticks, triggers and disconnect", () => {
    const pad = { connected:true, mapping:"standard", buttons:[], axes:[-1, 0.2, 1, -0.5] };
    pad.buttons[0] = { pressed:true };
    pad.buttons[6] = { pressed:false, value:0.15 };
    pad.buttons[7] = { pressed:true, value:0.95 };
    pad.buttons[16] = { pressed:true };
    let pads = [null, pad, { ...pad, mapping:"" }];
    const env = plugin({getGamepads: () => pads});
    assert.equal(env.kestrel_gamepads_poll(), 3);
    assert.equal(env.kestrel_gamepad_buttons(0), -1);
    assert.equal(env.kestrel_gamepad_buttons(1), 1 | (1 << 7) | (1 << 16));
    assert.equal(env.kestrel_gamepad_buttons(2), -1);
    for (const [axis, value] of [...pad.axes, 0.15, 0.95].entries()) {
        assert.equal(env.kestrel_gamepad_axis(1, axis), value);
    }
    pads = [];
    assert.equal(env.kestrel_gamepads_poll(), 0);
    assert.equal(env.kestrel_gamepad_buttons(1), -1);
});

test("missing or restricted gamepad API returns no slots", () => {
    assert.equal(plugin({}).kestrel_gamepads_poll(), 0);
    assert.equal(plugin({getGamepads() { throw new Error("blocked"); }}).kestrel_gamepads_poll(), 0);
});
