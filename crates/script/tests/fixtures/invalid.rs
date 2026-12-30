use kestrel::script::Context;

pub fn update(ctx: &mut Context) {
    ctx.state[0] += 1.0;
    ctx.turn(0.0, 0.0, f32::NAN);
}
