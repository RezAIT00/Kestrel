//! Sleep whole connected components. The dense indices here are valid until
//! World::remove_body, which rebuilds the membership after swap_remove.
use crate::{Body, BodyId, BodyKind, PhysicsError, Settings};
use glam::Vec3;

/// A connected set of dynamic bodies must remain below both limits continuously.
/// Distances are metres, angles are radians and times are seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SleepSettings {
    pub after_seconds: f32,
    pub linear_speed: f32,
    pub angular_speed: f32,
}

impl Default for SleepSettings {
    fn default() -> Self {
        Self {
            after_seconds: 0.6,
            linear_speed: 0.025,
            angular_speed: 0.04,
        }
    }
}

impl SleepSettings {
    pub(crate) fn validate(self) -> Result<(), PhysicsError> {
        if [self.after_seconds, self.linear_speed, self.angular_speed]
            .iter()
            .all(|n| n.is_finite() && *n > 0.0)
        {
            Ok(())
        } else {
            Err(PhysicsError::InvalidSettings)
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Node {
    root: usize,
    size: usize,
    quiet: f32,
    sleeping: bool,
    edited: bool,
}

impl Node {
    fn new(i: usize) -> Self {
        Self {
            root: i,
            size: 1,
            quiet: 0.0,
            sleeping: false,
            edited: true,
        }
    }
}

/// `nodes` always holds a flattened forest. We build a second forest in
/// `next`, so joining components never loses the old quiet times.
#[derive(Debug, Default)]
pub(crate) struct Sleep {
    pub config: Option<SleepSettings>,
    nodes: Vec<Node>,
    next: Vec<Node>,
    pub count: usize,
    idle: bool,
    signature: Option<(Vec3, Settings, f32)>,
}

impl Sleep {
    pub fn configure(&mut self, config: Option<SleepSettings>, len: usize) {
        self.config = config;
        self.nodes.clear();
        self.next.clear();
        if config.is_some() {
            self.nodes.extend((0..len).map(Node::new));
        }
        self.invalidate();
    }

    pub fn insert(&mut self) {
        if self.config.is_some() {
            self.nodes.push(Node::new(self.nodes.len()));
            self.idle = false;
        }
    }

    pub fn invalidate(&mut self) {
        for (i, n) in self.nodes.iter_mut().enumerate() {
            *n = Node::new(i);
        }
        self.count = 0;
        self.idle = false;
    }

    #[inline]
    pub fn asleep(&self, i: usize) -> bool {
        self.count > 0 && self.nodes[self.nodes[i].root].sleeping
    }

    pub fn edit(&mut self, i: usize) {
        if self.config.is_some() {
            self.nodes[i].edited = true;
            self.wake(i);
        }
    }

    pub fn wake(&mut self, i: usize) -> bool {
        if self.config.is_none() {
            return false;
        }
        self.idle = false;
        let root = self.nodes[i].root;
        let node = &mut self.nodes[root];
        node.quiet = 0.0;
        if !node.sleeping {
            return false;
        }
        node.sleeping = false;
        self.count -= node.size;
        true
    }

    pub fn begin(&mut self, gravity: Vec3, settings: &Settings, dt: f32) -> bool {
        if self.config.is_none() {
            return false;
        }
        if !self
            .signature
            .as_ref()
            .is_some_and(|(g, s, d)| *g == gravity && s == settings && *d == dt)
        {
            self.invalidate();
            self.signature = Some((gravity, settings.clone(), dt));
        }
        self.idle
    }

    /// A stationary support can touch several islands without joining them.
    /// A moving or newly edited support, or another awake dynamic body, can
    /// wake an island. Sensors never call this function for mere overlap.
    pub fn wake_candidate(&self, [a, b]: [usize; 2], bodies: &[(BodyId, Body)]) -> Option<usize> {
        let (resting, other) = match (self.asleep(a), self.asleep(b)) {
            (true, false) => (a, b),
            (false, true) => (b, a),
            _ => return None,
        };
        let body = &bodies[other].1;
        (self.nodes[other].edited || body.kind == BodyKind::Dynamic || moving(body))
            .then_some(resting)
    }

    pub fn finish(&mut self, bodies: &mut [(BodyId, Body)], edges: &[[usize; 2]], dt: f32) {
        let Some(config) = self.config else {
            return;
        };
        self.next.clear();
        // Keep prior sleeping islands intact even when they skipped collision
        // detection and have no live solver rows in this tick.
        for (i, (_, body)) in bodies.iter().enumerate() {
            let parent = self.nodes[self.nodes[i].root];
            let mut n = Node::new(i);
            n.edited = false;
            if parent.sleeping {
                n = self.nodes[i];
            } else if body.kind == BodyKind::Dynamic
                && body.linear_velocity.length_squared() < config.linear_speed.powi(2)
                && body.angular_velocity.length_squared() < config.angular_speed.powi(2)
                && body.loads() == (Vec3::ZERO, Vec3::ZERO)
            {
                n.quiet = parent.quiet + dt;
            }
            self.next.push(n);
        }
        for &[a, b] in edges {
            let first = &bodies[a].1;
            let second = &bodies[b].1;
            match (
                first.kind == BodyKind::Dynamic,
                second.kind == BodyKind::Dynamic,
            ) {
                (true, true) => join(&mut self.next, a, b),
                (true, false) if moving(second) => {
                    let r = root(&mut self.next, a);
                    self.next[r].quiet = 0.0;
                }
                (false, true) if moving(first) => {
                    let r = root(&mut self.next, b);
                    self.next[r].quiet = 0.0;
                }
                _ => {}
            }
        }
        self.count = 0;
        self.idle = true;
        for (i, (_, body)) in bodies.iter_mut().enumerate() {
            if body.kind != BodyKind::Dynamic {
                if moving(body) {
                    self.idle = false;
                }
                continue;
            }
            let r = root(&mut self.next, i);
            self.next[i].root = r;
            if self.next[r].quiet >= config.after_seconds {
                self.next[r].sleeping = true;
                body.linear_velocity = Vec3::ZERO;
                body.angular_velocity = Vec3::ZERO;
                self.count += 1;
            } else {
                self.idle = false;
            }
        }
        std::mem::swap(&mut self.nodes, &mut self.next);
    }
}

fn moving(b: &Body) -> bool {
    b.kind == BodyKind::Kinematic
        && (b.linear_velocity != Vec3::ZERO || b.angular_velocity != Vec3::ZERO)
}

fn root(nodes: &mut [Node], mut i: usize) -> usize {
    while i != nodes[i].root {
        nodes[i].root = nodes[nodes[i].root].root;
        i = nodes[i].root;
    }
    i
}

fn join(nodes: &mut [Node], a: usize, b: usize) {
    let (mut a, mut b) = (root(nodes, a), root(nodes, b));
    if a == b {
        return;
    }
    if nodes[a].size < nodes[b].size {
        std::mem::swap(&mut a, &mut b);
    }
    nodes[a].quiet = nodes[a].quiet.min(nodes[b].quiet);
    nodes[a].size += nodes[b].size;
    nodes[b].root = a;
}
