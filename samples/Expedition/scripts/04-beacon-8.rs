use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    ctx.state[0] += ctx.dt;
    let phase = 2.0 * ctx.state[0];
    ctx.offset(0.0, 0.06 * phase.sin(), 0.0);
    ctx.turn(0.0, 0.0, 0.07 * phase.cos() * ctx.dt);
}
