use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    if ctx.entered {
        ctx.set_signal(2, ctx.near(0.5));
    }
    if ctx.exited {
        ctx.set_signal(2, false);
    }
}
