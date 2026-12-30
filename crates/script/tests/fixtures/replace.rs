use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    ctx.state[0] += ctx.dt * 2.0;
    ctx.offset(0.0, ctx.state[0], 0.0);
}
