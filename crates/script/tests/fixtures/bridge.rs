use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    ctx.set_signal(3, ctx.signal(2));
}
