use crate::{CommandReport, Commands, World};

/// Stage order for [`Schedule::run`]. Each stage ends with a command flush.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    First,
    PreUpdate,
    Update,
    PostUpdate,
    Last,
}

type SystemFn = Box<dyn FnMut(&mut World, &mut Commands)>;

struct System {
    stage: Stage,
    order: i32,
    run: SystemFn,
}

/// Sequential systems ordered by stage, ascending order and then registration.
/// Systems may own state between runs. Scheduling never implicitly clears events.
#[derive(Default)]
pub struct Schedule {
    systems: Vec<System>,
    scratch: Commands,
}

impl Schedule {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register at order zero.
    pub fn add_system(
        &mut self,
        stage: Stage,
        system: impl FnMut(&mut World, &mut Commands) + 'static,
    ) -> &mut Self {
        self.add_ordered_system(stage, 0, system)
    }

    /// Lower orders execute earlier. Insertion after ties preserves
    /// registration order without sorting during a frame.
    pub fn add_ordered_system(
        &mut self,
        stage: Stage,
        order: i32,
        system: impl FnMut(&mut World, &mut Commands) + 'static,
    ) -> &mut Self {
        let index = self
            .systems
            .partition_point(|s| (s.stage, s.order) <= (stage, order));
        self.systems.insert(
            index,
            System {
                stage,
                order,
                run: Box::new(system),
            },
        );
        self
    }

    pub fn len(&self) -> usize {
        self.systems.len()
    }

    pub fn is_empty(&self) -> bool {
        self.systems.is_empty()
    }

    /// Run all registered stages once, flushing after each.
    pub fn run(&mut self, world: &mut World) -> CommandReport {
        self.execute(world, 0..self.systems.len())
    }

    /// Run and flush just one stage, e.g. for a separate fixed-step loop.
    pub fn run_stage(&mut self, stage: Stage, world: &mut World) -> CommandReport {
        let start = self.systems.partition_point(|s| s.stage < stage);
        let end = self.systems.partition_point(|s| s.stage <= stage);
        self.execute(world, start..end)
    }

    fn execute(&mut self, world: &mut World, range: std::ops::Range<usize>) -> CommandReport {
        let mut report = CommandReport::default();
        // A panicking system drops its pending commands instead of leaking
        // them into a later frame if the host catches the unwind.
        let mut commands = std::mem::take(&mut self.scratch);
        for stage in self.systems[range].chunk_by_mut(|a, b| a.stage == b.stage) {
            for system in stage {
                (system.run)(world, &mut commands);
            }
            commands.apply_into(world, &mut report);
        }
        self.scratch = commands;
        report
    }
}
