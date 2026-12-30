use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    ctx.set_signal(4, true);
    ctx.position = [1.0, 2.0, 3.0];
    loop {
        std::hint::spin_loop();
    }
}
