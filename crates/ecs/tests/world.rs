use kestrel_ecs::{Entity, NoSuchEntity, World};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

#[test]
fn stale_and_forged_handles_cannot_touch_recycled_slots() {
    let mut world = World::new();
    let a = world.spawn();
    let b = world.spawn();
    let c = world.spawn();
    assert_eq!(std::mem::size_of::<Entity>(), 8);
    assert_eq!(Entity::from_bits(b.to_bits()), b);
    world.insert(b, "old").unwrap();
    assert!(world.despawn(b));
    assert!(!world.despawn(b));
    assert!(world.is_alive(c));
    assert_eq!(world.entities().collect::<Vec<_>>(), [a, c]);
    assert_eq!(world.insert(b, "stale"), Err(NoSuchEntity(b)));
    assert_eq!(world.get::<&str>(b), None);
    let fresh = world.try_spawn().unwrap();
    assert_eq!(fresh.index(), b.index());
    assert_eq!(fresh.generation(), b.generation() + 1);
    assert!(!world.has::<&str>(fresh));
    world.insert(fresh, "new").unwrap();
    for invalid in [b, Entity::from_bits(0), Entity::from_bits(u64::MAX)] {
        assert!(!world.is_alive(invalid));
        assert_eq!(world.get::<&str>(invalid), None);
        assert_eq!(world.get_mut::<&str>(invalid), None);
        assert_eq!(world.insert(invalid, "bad"), Err(NoSuchEntity(invalid)));
        assert_eq!(world.remove::<&str>(invalid), None);
        assert!(!world.despawn(invalid));
    }
    assert_eq!(world.get::<&str>(fresh), Some(&"new"));
    assert_eq!(world.len(), 3);
}

#[test]
fn ownership_tracks_replacement_removal_despawn_and_clear() {
    struct Token(Rc<Cell<usize>>);
    impl Drop for Token {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    let drops = Rc::new(Cell::new(0));
    let token = || Token(drops.clone());
    let mut world = World::new();
    let [a, b, c] = std::array::from_fn(|_| world.spawn());
    for e in [a, b, c] {
        assert!(world.insert(e, token()).unwrap().is_none());
    }
    let replaced = world.insert(a, token()).unwrap().unwrap();
    let removed = world.remove::<Token>(b).unwrap();
    assert_eq!(drops.get(), 0);
    assert!(world.has::<Token>(c));
    drop((removed, replaced));
    assert_eq!(drops.get(), 2);
    world.despawn(a);
    assert_eq!(drops.get(), 3);
    assert!(world.insert(a, token()).is_err());
    assert_eq!(drops.get(), 4);
    world.clear_entities();
    assert_eq!(drops.get(), 5);
    let e = world.spawn();
    world.insert(e, token()).unwrap();
    drop(world);
    assert_eq!(drops.get(), 6);
}

#[test]
fn dense_order_sparse_high_indices_zero_sized_components_and_bulk_clear() {
    struct Marker;
    let mut world = World::default();
    world.reserve_entities(4096);
    world.reserve::<Marker>(4);
    let ids: Vec<_> = (0..4096).map(|_| world.spawn()).collect();
    for i in [4095, 3000, 0, 77] {
        world.insert(ids[i], Marker).unwrap();
    }
    world.remove::<Marker>(ids[3000]).unwrap();
    assert_eq!(world.query::<Marker>().len(), 3);
    assert_eq!(
        world
            .query_mut::<Marker>()
            .rev()
            .map(|(e, _)| e)
            .collect::<Vec<_>>(),
        [ids[0], ids[77], ids[4095]]
    );
    assert!(world.has::<Marker>(ids[77]));
    world.insert_resource(10_u16);
    world.send_event(5_u16);
    world.despawn(ids[15]);
    world.clear_entities();
    world.clear_entities();
    assert!(world.is_empty());
    assert_eq!(world.query::<Marker>().len(), 0);
    assert_eq!(world.resource::<u16>(), Some(&10));
    assert_eq!(world.events::<u16>(), &[5]);
    for _ in &ids {
        let e = world.spawn();
        assert!(world.is_alive(e));
        assert!(!world.has::<Marker>(e));
        world.insert(e, Marker).unwrap();
    }
    assert!(
        ids.iter()
            .all(|&e| !world.is_alive(e) && !world.has::<Marker>(e))
    );
    assert_eq!(world.query::<Marker>().len(), ids.len());
}

#[test]
fn joins_cope_with_missing_columns_and_reject_mutable_aliases() {
    let mut world = World::new();
    assert_eq!(world.query::<u32>().len(), 0);
    assert_eq!(world.query_mut::<u32>().len(), 0);
    assert_eq!(world.query2::<u32, i32>().count(), 0);
    assert_eq!(world.query2_mut::<u32, i32>().unwrap().count(), 0);
    world
        .for_each_mut_mut::<u32, i32>(|_, _, _| panic!())
        .unwrap();
    type Alias = u32;
    assert!(world.query2_mut::<u32, Alias>().is_err());
    assert!(
        world
            .for_each_mut_read::<u32, Alias>(|_, _, _| panic!())
            .is_err()
    );
    let conflict = world
        .for_each_mut_mut::<u32, Alias>(|_, _, _| panic!())
        .unwrap_err();
    assert_eq!(conflict.component, "u32");
    let e = world.spawn();
    world.insert(e, 8_u32).unwrap();
    assert_eq!(world.query2_mut::<u32, i32>().unwrap().count(), 0);
    assert!(world.query2_mut::<u32, u32>().is_err());
    let (id, left, right) = world.query2::<u32, u32>().next().unwrap();
    assert_eq!(id, e);
    assert!(std::ptr::eq(left, right));
}

#[test]
fn joins_follow_their_driving_table_even_when_rows_differ() {
    let mut world = World::new();
    let [a, b, c, d] = std::array::from_fn(|_| world.spawn());
    for (e, n) in [(a, 10), (b, 20), (c, 30), (d, 40)] {
        world.insert(e, n).unwrap();
    }
    for (e, n) in [(d, 4_u8), (b, 2)] {
        world.insert(e, n).unwrap();
    }
    let read = world
        .query2::<i32, u8>()
        .map(|(e, x, y)| (e, *x, *y))
        .collect::<Vec<_>>();
    assert_eq!(read, [(d, 40, 4), (b, 20, 2)]);
    let mut rows = world.query2_mut::<i32, u8>().unwrap();
    let (first, x1, y1) = rows.next().unwrap();
    let (second, x2, y2) = rows.next().unwrap();
    assert_eq!([first, second], [b, d]);
    assert!(rows.next().is_none());
    *x1 += i32::from(*y2);
    *x2 += i32::from(*y1);
    drop(rows);
    let mut seen = Vec::new();
    world
        .for_each_mut_mut::<i32, u8>(|e, x, y| {
            seen.push(e);
            *x += 1;
            *y *= 2;
        })
        .unwrap();
    assert_eq!(seen, [d, b]);
    world
        .for_each_mut_mut::<u8, i32>(|_, y, x| *x += i32::from(*y))
        .unwrap();
    assert_eq!(world.get::<i32>(a), Some(&10));
    assert_eq!(world.get::<i32>(b), Some(&29));
    assert_eq!(world.get::<i32>(c), Some(&30));
    assert_eq!(world.get::<i32>(d), Some(&51));
    world.remove::<i32>(c);
    world.remove::<i32>(a);
    world.remove::<u8>(d);
    world.insert(d, 8_u8).unwrap();
    assert_eq!(
        world.query2::<i32, u8>().map(|r| r.0).collect::<Vec<_>>(),
        [d, b]
    );
    assert_eq!(
        world.query2::<u8, i32>().map(|r| r.0).collect::<Vec<_>>(),
        [b, d]
    );
}

#[test]
fn sparse_callback_scans_shorter_column_and_skips_holes_after_recycling() {
    let mut world = World::new();
    let ids: Vec<_> = (0..256).map(|_| world.spawn()).collect();
    for &e in &ids {
        world.insert(e, 0_i32).unwrap();
    }
    for i in [255, 47, 16, 3] {
        world.insert(ids[i], i as u8).unwrap();
    }
    world.remove::<i32>(ids[47]);
    world.despawn(ids[16]);
    let recycled = world.spawn();
    assert_eq!(recycled.index(), ids[16].index());
    world.insert(recycled, 1024_i32).unwrap();
    let mut seen = Vec::new();
    world
        .for_each_mut_read::<i32, u8>(|e, x, y| {
            seen.push(e);
            *x += i32::from(*y);
        })
        .unwrap();
    assert_eq!(seen, [ids[255], ids[3]]);
    assert_eq!(world.get::<i32>(recycled), Some(&1024));
    assert_eq!(world.get::<i32>(ids[255]), Some(&255));
    assert_eq!(world.get::<i32>(ids[3]), Some(&3));
    assert_eq!(world.query2_mut::<i32, u8>().unwrap().count(), 2);
}

#[derive(Default)]
struct Reference {
    a: Option<i32>,
    b: Option<i64>,
}

fn compare(world: &World, model: &BTreeMap<Entity, Reference>) {
    assert_eq!(world.len(), model.len());
    assert_eq!(
        world.entities().collect::<BTreeSet<_>>(),
        model.keys().copied().collect()
    );
    for (&e, row) in model {
        assert!(world.is_alive(e));
        assert_eq!(world.get::<i32>(e).copied(), row.a);
        assert_eq!(world.get::<i64>(e).copied(), row.b);
    }
    assert_eq!(
        world.query::<i32>().len(),
        model.values().filter(|r| r.a.is_some()).count()
    );
    assert_eq!(
        world.query::<i64>().len(),
        model.values().filter(|r| r.b.is_some()).count()
    );
    let expected: Vec<_> = model
        .iter()
        .filter_map(|(&e, r)| Some((e, r.a?, r.b?)))
        .collect();
    let mut joined: Vec<_> = world
        .query2::<i32, i64>()
        .map(|(e, a, b)| (e, *a, *b))
        .collect();
    joined.sort_unstable();
    assert_eq!(joined, expected);
}

#[test]
fn deterministic_churn_matches_reference_map() {
    let mut world = World::new();
    let mut model = BTreeMap::<Entity, Reference>::new();
    let mut live = Vec::new();
    let mut old = Vec::new();
    let mut state = 0x6caf_02b1_u32;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize
    };
    for step in 0_i32..20_000 {
        let action = random() % 12;
        if step % 2000 == 0 {
            old.append(&mut live);
            world.clear_entities();
            model.clear();
        } else if live.is_empty() || action < 2 {
            let e = world.spawn();
            assert!(model.insert(e, Reference::default()).is_none());
            live.push(e);
        } else {
            let index = random() % live.len();
            let e = live[index];
            let row = model.get_mut(&e).unwrap();
            match action {
                2 => {
                    assert!(world.despawn(e));
                    model.remove(&e);
                    old.push(live.swap_remove(index));
                }
                3 | 4 => assert_eq!(world.insert(e, step).unwrap(), row.a.replace(step)),
                5 | 6 => assert_eq!(
                    world.insert(e, i64::from(step)).unwrap(),
                    row.b.replace(i64::from(step))
                ),
                7 => assert_eq!(world.remove::<i32>(e), row.a.take()),
                8 => assert_eq!(world.remove::<i64>(e), row.b.take()),
                9 => {
                    for (_, x, y) in world.query2_mut::<i32, i64>().unwrap() {
                        *x += *y as i32;
                    }
                    for r in model.values_mut() {
                        if let (Some(x), Some(y)) = (&mut r.a, r.b) {
                            *x += y as i32;
                        }
                    }
                }
                10 if !old.is_empty() => {
                    let stale = old[random() % old.len()];
                    assert!(!world.despawn(stale));
                    assert_eq!(world.insert(stale, step), Err(NoSuchEntity(stale)));
                    assert_eq!(world.remove::<i64>(stale), None);
                }
                _ => {
                    if let Some(a) = row.a.as_mut() {
                        *a += 1;
                        *world.get_mut::<i32>(e).unwrap() += 1;
                    }
                }
            }
        }
        if step % 47 == 0 {
            compare(&world, &model);
        }
    }
    compare(&world, &model);
}
