use kestrel::script::Context;

/// Parameter 0 is the signal number, parameter 1 the interaction radius.
/// Press Action near the switch to toggle a gate, a light or another script.
struct Switch {
    channel: u8,
    radius: f32,
}

impl Switch {
    fn step(self, ctx: &mut Context) {
        let nearby = ctx.near(self.radius);
        let pressed = ctx.action && ctx.state[0] == 0.0;
        ctx.state[0] = if ctx.action { 1.0 } else { 0.0 };

        let mut lit = ctx.signal(self.channel);
        if pressed && nearby {
            lit = !lit;
            ctx.set_signal(self.channel, lit);
            ctx.ping();
        }
        ctx.tint = match (lit, nearby) {
            (true, _) => [0.35, 1.0, 0.73],
            (false, true) => [1.0, 0.72, 0.32],
            (false, false) => [0.6, 0.62, 0.7],
        };
    }
}

pub fn update(ctx: &mut Context) {
    let channel = (ctx.params[0] as u8).clamp(1, 32);
    let radius = if ctx.params[1] > 0.0 {
        ctx.params[1]
    } else {
        2.0
    };
    Switch { channel, radius }.step(ctx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_toggle_per_press() {
        let mut ctx = Context {
            has_player: true,
            distance: 1.0,
            action: true,
            ..Default::default()
        };
        update(&mut ctx);
        assert_eq!(ctx.enable, 1);
        assert!(ctx.ping);

        // The engine sends the next tick's inputs and the last committed state.
        let mut next = Context {
            channels: 1,
            enable: 0,
            ping: false,
            ..ctx
        };
        update(&mut next);
        assert_eq!((next.enable, next.disable), (0, 0));
        assert!(!next.ping);
        next.action = false;
        update(&mut next);
        next.action = true;
        update(&mut next);
        assert_eq!(next.disable, 1);
    }

    #[test]
    fn ignore_a_distant_player() {
        let mut ctx = Context {
            has_player: true,
            action: true,
            distance: 4.5,
            ..Default::default()
        };
        update(&mut ctx);
        assert_eq!((ctx.enable, ctx.disable), (0, 0));
        assert!(!ctx.ping);
    }
}
