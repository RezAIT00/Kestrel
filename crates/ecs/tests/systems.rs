use kestrel_ecs::{CommandReport, Commands, Entity, Schedule, Stage, World};
use std::cell::Cell;
use std::rc::Rc;

#[test]
fn resources_events_and_components_have_independent_type_namespaces() {
    let mut world = World::new();
    let e = world.spawn();
    world.insert(e, 4_i32).unwrap();
    assert_eq!(world.resource::<i32>(), None);
    assert_eq!(world.insert_resource(2_i32), None);
    assert_eq!(world.insert_resource(3_i32), Some(2));
    *world.resource_mut::<i32>().unwrap() += 1;
    assert!(world.events::<i32>().is_empty());
    assert_eq!(world.drain_events::<i32>().count(), 0);
    world.send_event(10_i32);
    world.send_event(50_i64);
    let (components, resources, events) = world.split();
    resources.get_or_insert_with::<i32>(|| panic!("already present"));
    let counter = resources.get_or_insert_with(|| Rc::new(Cell::new(1)));
    for (id, n) in components.query_mut::<i32>() {
        counter.set(counter.get() + 1);
        *n += 2;
        events.send(*n);
        events.send(id);
    }
    assert_eq!(world.events::<i32>(), &[10, 6]);
    assert_eq!(world.events::<i32>(), &[10, 6]);
    assert_eq!(world.events::<Entity>(), &[e]);
    assert_eq!(world.remove_resource::<i32>(), Some(4));
    assert_eq!(world.remove_resource::<i32>(), None);
    assert_eq!(world.resource::<Rc<Cell<i32>>>().unwrap().get(), 2);
    assert_eq!(world.get::<i32>(e), Some(&6));
    assert_eq!(world.drain_events::<i32>().next(), Some(10));
    assert!(world.events::<i32>().is_empty());
    assert_eq!(world.events::<i64>(), &[50]);
    world.send_event(20_i32);
    world.send_event(30_i32);
    assert_eq!(world.drain_events::<i32>().collect::<Vec<_>>(), [20, 30]);
    world.clear_events();
    assert!(world.events::<i64>().is_empty());
    assert!(world.events::<Entity>().is_empty());
    world.send_event(60_i64);
    assert_eq!(world.events::<i64>(), &[60]);
}

#[test]
fn command_flush_orders_operations_and_revalidates_even_after_slot_reuse() {
    let mut world = World::new();
    let original = world.spawn();
    world.insert(original, 7_u32).unwrap();
    let mut commands = Commands::new();
    for (e, value) in world.query::<u32>() {
        commands.send_event(*value);
        commands.remove::<i32>(e);
        commands.remove::<u32>(e);
        commands.insert(e, 11_u32);
        commands.push(move |w| w.send_event(*w.get::<u32>(e).unwrap()));
        commands.despawn(e);
        commands.spawn(|w, new_id| {
            w.insert(new_id, 99_u32).unwrap();
            w.insert_resource(new_id);
        });
        commands.insert(e, 1_u32);
        commands.remove::<u32>(e);
        commands.despawn(e);
    }
    assert_eq!(commands.len(), 10);
    assert_eq!(world.get::<u32>(original), Some(&7));
    assert!(world.events::<u32>().is_empty());
    assert_eq!(
        commands.apply(&mut world),
        CommandReport {
            applied: 6,
            stale: 3,
            missing: 1,
            exhausted: 0,
        }
    );
    let fresh = *world.resource::<Entity>().unwrap();
    assert_eq!(fresh.index(), original.index());
    assert_ne!(fresh, original);
    assert_eq!(world.get::<u32>(fresh), Some(&99));
    assert_eq!(world.events::<u32>(), &[7, 11]);
    assert!(commands.is_empty());
    commands.push(|_| panic!("discarded"));
    commands.clear();
    assert_eq!(commands.apply(&mut world), CommandReport::default());
}

#[test]
fn systems_observe_immediate_changes_and_stage_boundary_flushes() {
    let mut world = World::new();
    let e = world.spawn();
    world.insert(e, 2_u32).unwrap();
    let mut schedule = Schedule::new();
    schedule.add_system(Stage::PostUpdate, move |w, commands| {
        assert_eq!(w.get::<u32>(e), Some(&10));
        assert_eq!(w.events::<u32>(), &[3, 4, 5]);
        commands.despawn(e);
    });
    schedule.add_system(Stage::Update, move |w, commands| {
        *w.get_mut::<u32>(e).unwrap() += 1;
        w.send_event(3_u32);
        commands.insert(e, 10_u32);
        commands.send_event(5_u32);
    });
    schedule.add_system(Stage::Update, move |w, _| {
        assert_eq!(w.get::<u32>(e), Some(&3));
        assert_eq!(w.events::<u32>(), &[3]);
        w.send_event(4_u32);
    });
    schedule.add_system(Stage::Last, move |w, commands| {
        assert!(!w.is_alive(e));
        commands.despawn(e);
        commands.send_event(6_u32);
    });
    assert_eq!(
        schedule.run(&mut world),
        CommandReport {
            applied: 4,
            stale: 1,
            missing: 0,
            exhausted: 0,
        }
    );
    assert_eq!(world.events::<u32>(), &[3, 4, 5, 6]);
}

#[test]
fn priorities_ties_and_system_local_state_are_stable() {
    let mut world = World::new();
    let mut schedule = Schedule::new();
    assert!(schedule.is_empty());
    assert_eq!(schedule.run(&mut world), CommandReport::default());
    for (stage, order, label) in [
        (Stage::Last, i32::MIN, 7),
        (Stage::Update, 0, 4),
        (Stage::Update, i32::MAX, 6),
        (Stage::PreUpdate, i32::MAX, 2),
        (Stage::First, 0, 1),
        (Stage::Update, 0, 5),
        (Stage::Update, -1, 3),
    ] {
        let mut runs = 0;
        schedule.add_ordered_system(stage, order, move |_, commands| {
            commands.send_event(label + 10 * runs);
            runs += 1;
        });
    }
    assert_eq!(schedule.len(), 7);
    assert_eq!(
        schedule.run_stage(Stage::PostUpdate, &mut world),
        CommandReport::default()
    );
    assert_eq!(schedule.run(&mut world).applied, 7);
    assert_eq!(schedule.run_stage(Stage::Update, &mut world).applied, 4);
    assert_eq!(schedule.run(&mut world).applied, 7);
    assert_eq!(
        world.events::<i32>(),
        &[
            1, 2, 3, 4, 5, 6, 7, 13, 14, 15, 16, 11, 12, 23, 24, 25, 26, 17
        ]
    );
}

#[cfg(panic = "unwind")]
#[test]
fn panics_do_not_replay_commands_in_the_following_frame() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let mut world = World::new();
    let mut schedule = Schedule::new();
    let mut first = true;
    schedule.add_system(Stage::Update, move |_, commands| {
        if std::mem::take(&mut first) {
            commands.send_event(1_i32);
            panic!("abort this stage");
        }
        commands.send_event(2_i32);
    });
    assert!(catch_unwind(AssertUnwindSafe(|| schedule.run(&mut world))).is_err());
    assert_eq!(schedule.run(&mut world).applied, 1);
    let mut commands = Commands::new();
    commands.send_event(3_i32);
    commands.push(|_| panic!("abort this flush"));
    commands.send_event(4_i32);
    assert!(catch_unwind(AssertUnwindSafe(|| commands.apply(&mut world))).is_err());
    assert!(commands.is_empty());
    assert_eq!(world.events::<i32>(), &[2, 3]);
}
