use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    ctx.turn(0.0, ctx.dt * 1.5, 0.0);
}
