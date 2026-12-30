use crate::{
    Axis, Button, DeadZone, GamepadButton, GestureKind, Key, MouseButton, device::Devices,
};
use std::collections::{BTreeMap, VecDeque};

/// Alternative bindings for an action compete by absolute value. First wins ties.
#[derive(Debug, Clone, PartialEq)]
pub enum Binding {
    Button(Button),
    /// All members must be down at the same instant. An empty chord is inactive.
    Chord(Vec<Button>),
    /// Opposite inputs cancel.
    DigitalAxis {
        negative: Button,
        positive: Button,
    },
    Axis {
        id: u8,
        axis: Axis,
        zone: DeadZone,
    },
    /// Signed threshold, e.g. -0.6 for left, 0.6 for right. Zero is inactive.
    AxisButton {
        id: u8,
        axis: Axis,
        threshold: f32,
    },
    /// A momentary press and release for each recognized gesture of this kind.
    Gesture(GestureKind),
}

impl Binding {
    pub fn chord<B: Into<Button>>(members: impl IntoIterator<Item = B>) -> Self {
        Self::Chord(members.into_iter().map(Into::into).collect())
    }

    pub fn digital_axis(negative: impl Into<Button>, positive: impl Into<Button>) -> Self {
        Self::DigitalAxis {
            negative: negative.into(),
            positive: positive.into(),
        }
    }

    fn value(&self, devices: &Devices, pulse: Option<GestureKind>) -> f32 {
        let held = |b: &Button| devices.held.contains(b);
        let axis_value = |id: u8, axis: Axis| devices.pads.get(&id).map_or(0.0, |p| p.axis(axis));
        let active = match *self {
            Self::Button(b) => held(&b),
            Self::Chord(ref members) => !members.is_empty() && members.iter().all(held),
            Self::DigitalAxis { negative, positive } => {
                return (i8::from(held(&positive)) - i8::from(held(&negative))) as f32;
            }
            Self::Axis { id, axis, zone } => return zone.apply(axis_value(id, axis)),
            Self::AxisButton {
                id,
                axis,
                threshold,
            } => {
                let value = axis_value(id, axis);
                (threshold < 0.0 && value <= threshold) || (threshold > 0.0 && value >= threshold)
            }
            Self::Gesture(kind) => pulse == Some(kind),
        };
        f32::from(active)
    }
}

impl From<Button> for Binding {
    fn from(button: Button) -> Self {
        Self::Button(button)
    }
}

impl From<Key> for Binding {
    fn from(key: Key) -> Self {
        Self::Button(key.into())
    }
}

impl From<MouseButton> for Binding {
    fn from(button: MouseButton) -> Self {
        Self::Button(button.into())
    }
}

impl From<(u8, GamepadButton)> for Binding {
    fn from(button: (u8, GamepadButton)) -> Self {
        Self::Button(button.into())
    }
}

impl From<GestureKind> for Binding {
    fn from(kind: GestureKind) -> Self {
        Self::Gesture(kind)
    }
}

/// Named set of bindings. Higher contexts override lower ones by action name.
#[derive(Clone, Debug, Default)]
pub struct Context {
    pub name: String,
    bindings: BTreeMap<String, Vec<Binding>>,
    modal: bool,
}

impl Context {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// Block all actions below this context, even names not bound here.
    pub fn modal(mut self) -> Self {
        self.modal = true;
        self
    }

    pub fn bind(&mut self, action: impl Into<String>, binding: impl Into<Binding>) -> &mut Self {
        let list = self.bindings.entry(action.into()).or_default();
        let binding = binding.into();
        if !list.contains(&binding) {
            list.push(binding);
        }
        self
    }

    /// Replace every alternative on this action.
    pub fn rebind(&mut self, action: impl Into<String>, binding: impl Into<Binding>) -> &mut Self {
        self.bindings.insert(action.into(), vec![binding.into()]);
        self
    }

    /// Remove the local override, revealing any binding below this context.
    pub fn unbind(&mut self, action: &str) -> Option<Vec<Binding>> {
        self.bindings.remove(action)
    }

    pub fn bindings(&self, action: &str) -> &[Binding] {
        self.bindings.get(action).map_or(&[], Vec::as_slice)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &[Binding])> {
        self.bindings
            .iter()
            .map(|(name, bindings)| (name.as_str(), bindings.as_slice()))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ActionState {
    /// Value after the last event, in -1..=1.
    pub value: f32,
    pub down: bool,
    /// Both edge flags can be true in the same tick.
    pub pressed: bool,
    pub released: bool,
}

#[derive(Debug, Clone, Default)]
struct Action {
    state: ActionState,
    bindings: Vec<Binding>,
    layer: u64,
    presses: VecDeque<(u64, f64)>,
}

impl Action {
    fn sample(&mut self, devices: &Devices, pulse: Option<GestureKind>, tick: u64, time: f64) {
        let mut value = 0.0_f32;
        for binding in &self.bindings {
            let candidate = binding.value(devices, pulse);
            if candidate.abs() > value.abs() {
                value = candidate;
            }
        }
        let down = value != 0.0;
        if down && !self.state.down {
            self.state.pressed = true;
            // Bounded even during paused (zero-dt) simulation.
            if self.presses.len() == 32 {
                self.presses.pop_front();
            }
            self.presses.push_back((tick, time));
        } else if !down && self.state.down {
            self.state.released = true;
        }
        self.state.down = down;
        self.state.value = value;
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Actions {
    base: Context,
    stack: Vec<(u64, Context)>,
    last_layer: u64,
    dirty: bool,
    active: BTreeMap<String, Action>,
    tick: u64,
    time: f64,
}

impl Default for Actions {
    fn default() -> Self {
        Self {
            base: Context::new("default"),
            stack: Vec::new(),
            last_layer: 0,
            dirty: false,
            active: BTreeMap::new(),
            tick: 0,
            time: 0.0,
        }
    }
}

impl Actions {
    pub fn context(&self) -> &Context {
        self.stack.last().map_or(&self.base, |(_, ctx)| ctx)
    }

    pub fn context_mut(&mut self) -> &mut Context {
        self.dirty = true;
        self.stack.last_mut().map_or(&mut self.base, |(_, ctx)| ctx)
    }

    pub fn push(&mut self, context: Context) {
        self.dirty = true;
        // Popping a menu and pushing an identically bound one on the same
        // tick must not carry buffered presses across the change.
        self.last_layer = self.last_layer.wrapping_add(1);
        self.stack.push((self.last_layer, context));
    }

    pub fn pop(&mut self) -> Option<Context> {
        let (_, context) = self.stack.pop()?;
        self.dirty = true;
        Some(context)
    }

    pub fn get(&self, name: &str) -> ActionState {
        self.active
            .get(name)
            .map_or(ActionState::default(), |a| a.state)
    }

    pub fn clear_buffer(&mut self) {
        for action in self.active.values_mut() {
            action.presses.clear();
        }
    }

    pub fn consume(&mut self, name: &str, window: f32) -> bool {
        if !window.is_finite() || window < 0.0 {
            return false;
        }
        let Some(action) = self.active.get_mut(name) else {
            return false;
        };
        let index = action.presses.iter().position(|&(tick, time)| {
            tick == self.tick || (window > 0.0 && self.time - time <= window as f64)
        });
        index.is_some_and(|i| action.presses.remove(i).is_some())
    }

    pub fn begin_tick(&mut self, devices: &Devices, tick: u64, time: f64) {
        self.tick = tick;
        self.time = time;
        self.active.retain(|_, a| {
            a.state.pressed = false;
            a.state.released = false;
            !a.bindings.is_empty()
        });

        if self.dirty {
            self.resolve();
            self.sample(devices, None);
        }
    }

    fn resolve(&mut self) {
        self.dirty = false;
        let mut resolved = BTreeMap::new();
        let layers = self.stack.iter().map(|(id, ctx)| (*id, ctx));
        for (index, ctx) in std::iter::once((0, &self.base)).chain(layers) {
            if ctx.modal {
                resolved.clear();
            }
            for (name, bindings) in ctx.iter() {
                resolved.insert(name, (index, bindings));
            }
        }
        // Keep removed actions through this tick for their release edge.
        for (name, action) in &mut self.active {
            if !resolved.contains_key(name.as_str()) {
                action.bindings.clear();
                action.presses.clear();
            }
        }
        for (name, (layer, bindings)) in resolved {
            let action = self.active.entry(name.to_owned()).or_default();
            if action.layer != layer || action.bindings != bindings {
                action.presses.clear();
                action.layer = layer;
                action.bindings = bindings.to_vec();
            }
        }
    }

    pub fn sample(&mut self, devices: &Devices, pulse: Option<GestureKind>) {
        for action in self.active.values_mut() {
            action.sample(devices, pulse, self.tick, self.time);
        }
    }
}
