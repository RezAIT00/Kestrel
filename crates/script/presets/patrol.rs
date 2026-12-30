use kestrel::script::Context;

/// Parameters are speed, phase and displacement on each axis.
pub fn update(ctx: &mut Context) {
    let [speed, phase, x, y, z, ..] = ctx.params;
    let wave = (ctx.time * speed + phase).sin();
    ctx.offset(wave * x, wave * y, wave * z);
}
