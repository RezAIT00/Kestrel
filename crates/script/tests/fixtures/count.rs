use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    if ctx.first {
        ctx.state[0] = ctx.params[0];
    }
    ctx.state[0] += ctx.params[1];
    ctx.offset(0.0, ctx.state[0], 0.0);
}
