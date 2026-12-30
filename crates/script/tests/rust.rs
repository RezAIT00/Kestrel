use kestrel_script::{Context, MAX_MODULE, Program, decode, encode};
const FLOAT: &[u8] = include_bytes!("../presets/float.wasm");
const COUNT: &[u8] = include_bytes!("fixtures/count.wasm");

fn context() -> Context {
    Context {
        tick: 1,
        dt: 1. / 60.,
        time: 1. / 60.,
        tint: [1.; 3],
        origin: [3., 2., 1.],
        position: [3., 2., 1.],
        params: [0., 1., 0., 0., 0., 0., 0., 0.],
        ..Default::default()
    }
}

#[test]
fn all_presets_match_their_editable_rust_files() {
    macro_rules! check {
        ($preset:literal) => {{
            let source = include_str!(concat!("../presets/", $preset, ".rs"));
            let bytes = include_bytes!(concat!("../presets/", $preset, ".wasm"));
            let program = Program::from_scene(source, &encode(bytes)).unwrap();
            let mut instance = program.instantiate().unwrap();
            let mut frame = context();
            frame.params[0] = 1.;
            instance.update(&mut frame).unwrap();
            assert!(frame.first);
        }};
    }
    check!("float");
    check!("patrol");
    check!("spin");
    check!("signal");
    check!("pulse");
    check!("plate");
    check!("switch");
}

#[test]
fn switch_changes_channel_once_per_action_in_range() {
    let code = Program::load(include_bytes!("../presets/switch.wasm")).unwrap();
    let mut guest = code.instantiate().unwrap();
    let mut step = |distance, action, channels| {
        let mut ctx = Context {
            params: [4., 1.5, 0., 0., 0., 0., 0., 0.],
            has_player: true,
            distance,
            action,
            channels,
            ..context()
        };
        guest.update(&mut ctx).unwrap();
        (ctx.enable, ctx.disable, ctx.ping)
    };
    assert_eq!(step(1.75, true, 0), (0, 0, false));
    assert_eq!(step(1., true, 0), (0, 0, false));
    assert_eq!(step(1., false, 0), (0, 0, false));
    assert_eq!(step(1., true, 0), (8, 0, true));
    assert_eq!(step(1., true, 8), (0, 0, false));
    assert_eq!(step(1., false, 8), (0, 0, false));
    assert_eq!(step(1., true, 8), (0, 8, true));
}

#[test]
fn float_is_standard_rust_and_transfers_state() {
    let program = Program::load(FLOAT).unwrap();
    assert!(program.source().unwrap().contains("phase.sin()"));
    let mut guest = program.instantiate().unwrap();
    let mut ctx = context();
    guest.update(&mut ctx).unwrap();
    assert!((ctx.position[1] - 2. - 0.06 * (2. * ctx.dt).sin()).abs() < 1e-6);
    assert_eq!(guest.state()[0], ctx.dt);
    let mut next = Program::load(include_bytes!("fixtures/replace.wasm"))
        .unwrap()
        .instantiate()
        .unwrap();
    next.inherit(&guest);
    next.update(&mut ctx).unwrap();
    assert!(!ctx.first);
    assert!((ctx.position[1] - 2. - 3. * ctx.dt).abs() < 1e-6);
}

#[test]
fn copies_of_a_program_have_independent_state() {
    let code = Program::load(COUNT).unwrap();
    let mut a = code.instantiate().unwrap();
    let mut b = code.instantiate().unwrap();
    let mut ctx = context();
    a.update(&mut ctx).unwrap();
    a.update(&mut ctx).unwrap();
    assert_eq!(a.state()[0], 2.);
    ctx.params[0] = 7.;
    b.update(&mut ctx).unwrap();
    assert_eq!(b.state()[0], 8.);
    assert_eq!(a.state()[0], 2.);
}

#[test]
fn guest_traps_and_invalid_outputs_never_commit() {
    for (module, kind) in [
        (&include_bytes!("fixtures/invalid.wasm")[..], "non-finite"),
        (&include_bytes!("fixtures/fuel.wasm")[..], "fuel"),
        (&include_bytes!("fixtures/fault.wasm")[..], "trapped"),
    ] {
        let mut guest = Program::load(module).unwrap().instantiate().unwrap();
        let mut ctx = context();
        ctx.action = true;
        let before = ctx;
        assert!(guest.update(&mut ctx).unwrap_err().contains(kind));
        assert_eq!(ctx, before);
        assert_eq!(guest.state(), &[0.; 32]);
    }
}

#[test]
fn retained_sources_are_bounded_and_normalized() {
    let text = include_str!("../presets/float.rs");
    let encoded = encode(FLOAT);
    assert!(
        Program::from_scene(&format!("\u{feff}{}", text.replace('\n', "\r\n")), &encoded).is_ok()
    );
    assert!(Program::from_scene("pub fn update() {}", &encoded).is_err());
    assert!(Program::from_scene(text, "").is_err());
    assert!(decode("not base64!").is_err());
    assert!(Program::load(&vec![0; MAX_MODULE + 1]).is_err());
    assert!(Program::load(&FLOAT[..FLOAT.len() - 2]).is_err());
    assert!(Program::load(b"\0asm\x01\0\0\0").is_err());
    assert!(Program::load(b"no wasm").is_err());
}

#[test]
fn transport_preserves_each_input_and_output() {
    let mut ctx = context();
    ctx.look = [9., -1.];
    ctx.axis = [0.75, -0.25];
    ctx.entered = true;
    ctx.action = true;
    ctx.channels = 0b101;
    ctx.state[31] = 88.;
    ctx.params[7] = 0.25;
    ctx.score = u32::MAX;
    ctx.tick = u32::MAX;
    ctx.jump = true;
    ctx.forward = [1., 2., 3.];
    ctx.ping();
    ctx.set_signal(32, true);
    ctx.set_signal(1, false);
    assert!(ctx.signal(1) && !ctx.signal(2));
    assert_eq!(ctx.enable, 1 << 31);
    assert_eq!(ctx.disable, 1);
    assert_eq!(Context::from_words(ctx.to_words()), ctx);
}
