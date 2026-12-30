use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    let phase = ctx.time * 3.0;
    let strength = 0.65 + 0.35 * phase.sin();
    ctx.tint = [strength, strength, 1.0];
    if ctx.entered {
        ctx.ping();
    }
}
