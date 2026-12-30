use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    ctx.tint = if ctx.signal((ctx.params[0] as u8).clamp(1, 32)) {
        [0.41, 0.74, 0.74]
    } else {
        [1.0; 3]
    };
}
