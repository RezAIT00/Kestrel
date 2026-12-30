// Load after miniquad's gl.js and before load(wasm_path).
miniquad_add_plugin({
    name: "kestrel_gamepads",
    version: 1,
    register_plugin(imports) {
        let pads = [];
        imports.env.kestrel_gamepads_poll = () => {
            try {
                pads = navigator.getGamepads?.() ?? [];
            } catch {
                // Permissions Policy can block the Gamepad API in an iframe.
                pads = [];
            }
            return pads.length;
        };
        imports.env.kestrel_gamepad_buttons = (slot) => {
            const pad = pads[slot];
            if (!pad?.connected || pad.mapping !== "standard") return -1;
            let bits = 0;
            for (let i = 0; i < 17; ++i) {
                if (pad.buttons[i]?.pressed) bits |= 1 << i;
            }
            return bits;
        };
        imports.env.kestrel_gamepad_axis = (slot, axis) => {
            const pad = pads[slot];
            if (axis < 4) return pad.axes[axis] ?? 0;
            return pad.buttons[axis + 2]?.value ?? 0; // Axes 4,5 are buttons 6,7.
        };
    }
});
