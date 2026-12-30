//! Local imitation learning. A policy observes the current world, never a
//! playback cursor. Training and evaluation own fresh, isolated simulations.
mod coach;
use crate::{
    tools::{append_cues, observation},
    *,
};
pub use coach::Coach;
use glam::Vec2;
use kestrel_ai::imitation::{
    Classifier, Example, MAX_CLASSES, MAX_DEPTH, MAX_OBSERVATIONS, Prediction, Rule,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const POLICY_FEATURES: [&str; 12] = [
    "collected",
    "goal_dx",
    "goal_dy",
    "goal_distance",
    "x",
    "y",
    "velocity_x",
    "velocity_y",
    "grounded",
    "has_goal",
    "hits",
    "score",
];
const N: usize = POLICY_FEATURES.len();

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyDomain {
    #[serde(rename = "2d")]
    Planar,
    #[serde(rename = "3d")]
    Ground,
    Platform,
    Walk,
}
impl PolicyDomain {
    pub fn of(sim: &Simulation) -> Result<Self> {
        require(
            sim.player().is_some(),
            "a policy requires a player controller",
        )?;
        Ok(if sim.platform.is_some() {
            Self::Platform
        } else if sim.walk.is_some() {
            Self::Walk
        } else if sim.environment.is_2d() {
            Self::Planar
        } else {
            Self::Ground
        })
    }
}

fn features(sim: &Simulation) -> Result<[f32; N]> {
    let player = sim.player().ok_or_else(|| Error("player missing".into()))?;
    let env = sim.environment;
    let p = env.planar(player.center());
    let goal = sim
        .switch_targets()
        .map(|(_, at)| at - p)
        .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .or_else(|| {
            sim.pickups()
                .map(|o| env.planar(o.center()) - p)
                .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        });
    let target = goal.unwrap_or(Vec2::ZERO);
    let velocity = sim.platform.map_or_else(
        || env.planar(player.center() - player.previous.w_axis.truncate()) * HZ as f32,
        |s| s.velocity,
    );
    let grounded = sim.platform.is_some_and(|s| s.grounded) || sim.walk.is_some_and(|s| s.grounded);
    // Round away transform noise. The tree should never make a jump decision
    // from sub-pixel differences in two equal nominal movement speeds.
    let v = (velocity * 128.).round() / 128.;
    Ok([
        sim.collected as f32,
        target.x,
        target.y,
        target.length(),
        p.x,
        p.y,
        v.x,
        v.y,
        f32::from(grounded),
        f32::from(goal.is_some()),
        sim.hits as f32,
        sim.score as f32,
    ])
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyFile {
    pub version: u8,
    pub domain: PolicyDomain,
    pub actions: Vec<Controls>,
    pub rules: Vec<Rule>,
}
#[derive(Debug, Clone, Serialize)]
pub struct PolicyReport {
    pub demonstrations: usize,
    pub observations: usize,
    pub classes: usize,
    pub depth: usize,
    pub nodes: usize,
    pub matched: usize,
    pub agreement: f64,
    pub splits: BTreeMap<&'static str, usize>,
}

#[derive(Debug, Clone)]
pub struct Controller {
    domain: PolicyDomain,
    actions: Vec<Controls>,
    classifier: Classifier<N>,
}

fn valid_controls(c: Controls) -> Result<()> {
    require(
        c.valid()
            && c.axis.abs().max_element() <= 10.
            && c.target
                .is_none_or(|p| p.is_finite() && p.abs().max_element() <= 1e6),
        "policy has invalid controller values",
    )
}

fn checked(e: kestrel_ai::imitation::Error) -> Error {
    Error(e.to_string())
}
impl Controller {
    /// Reject malformed models, including invalid child references, before use.
    pub fn load(file: PolicyFile) -> Result<Self> {
        require(file.version == 1, "unsupported policy version")?;
        for &c in &file.actions {
            valid_controls(c)?;
        }
        let classifier = Classifier::from_rules(file.rules, file.actions.len()).map_err(checked)?;
        Ok(Self {
            domain: file.domain,
            actions: file.actions,
            classifier,
        })
    }
    pub fn export(&self) -> PolicyFile {
        PolicyFile {
            version: 1,
            domain: self.domain,
            actions: self.actions.clone(),
            rules: self.classifier.rules().to_vec(),
        }
    }
    pub fn train(scene: &Scene, demos: &[Replay], depth: usize) -> Result<(Self, PolicyReport)> {
        let prepared = Prepared::compile(scene, None)?;
        Self::train_with(demos, depth, |_| Simulation::instantiate(scene, &prepared))
    }
    fn train_with(
        demos: &[Replay],
        depth: usize,
        instantiate: impl Fn(usize) -> Result<Simulation>,
    ) -> Result<(Self, PolicyReport)> {
        require(
            !demos.is_empty() && demos.len() <= 16,
            "provide 1..16 demonstrations",
        )?;
        require(
            (1..=MAX_DEPTH).contains(&depth),
            "policy depth must be 1..24",
        )?;
        let mut total = 0;
        for tape in demos {
            total += tape.validate()? as usize;
        }
        require(
            total <= MAX_OBSERVATIONS,
            "at most 14400 demonstration ticks",
        )?;
        let mut samples = Vec::with_capacity(total);
        let mut actions = Vec::new();
        let mut labels = BTreeMap::new();
        let mut domain = None;
        for (i, tape) in demos.iter().enumerate() {
            let mut sim = instantiate(i)?;
            domain = Some(PolicyDomain::of(&sim)?);
            for input in tape.inputs() {
                valid_controls(input)?;
                let key = (
                    input.axis.to_array().map(f32::to_bits),
                    input.action,
                    input.jump,
                    input.look.to_array().map(f32::to_bits),
                    input.target.map(|p| p.to_array().map(f32::to_bits)),
                );
                let class = *labels.entry(key).or_insert_with(|| {
                    actions.push(input);
                    (actions.len() - 1) as u16
                });
                require(
                    actions.len() <= MAX_CLASSES,
                    "at most 4096 distinct control actions",
                )?;
                samples.push(Example {
                    state: features(&sim)?,
                    class,
                });
                sim.step(input)?;
                if let Some((id, message)) = sim.faults().next() {
                    return Err(Error(format!(
                        "demonstration tick {}: node {id}: {message}",
                        sim.tick
                    )));
                }
            }
        }
        let classifier = Classifier::fit(&samples, depth).map_err(checked)?;
        let mut splits = BTreeMap::new();
        let mut matched = 0;
        for rule in classifier.rules() {
            match *rule {
                Rule::Split { feature, .. } => {
                    *splits
                        .entry(POLICY_FEATURES[usize::from(feature)])
                        .or_default() += 1
                }
                Rule::Leaf { matched: n, .. } => matched += n as usize,
            }
        }
        let report = PolicyReport {
            demonstrations: demos.len(),
            observations: total,
            classes: actions.len(),
            depth: classifier.depth(),
            nodes: classifier.rules().len(),
            matched,
            agreement: matched as f64 / total as f64,
            splits,
        };
        Ok((
            Self {
                domain: domain.unwrap(),
                actions,
                classifier,
            },
            report,
        ))
    }
    pub fn check(&self, sim: &Simulation) -> Result<()> {
        require(
            self.domain == PolicyDomain::of(sim)?,
            "policy movement mode does not match the scene",
        )
    }
    /// Select a control from the live world. No training examples, timestamps
    /// or input tapes are consulted during this call.
    pub fn decide(&self, sim: &Simulation) -> Result<(Controls, Prediction)> {
        self.check(sim)?;
        let prediction = self.classifier.predict(&features(sim)?).map_err(checked)?;
        Ok((self.actions[usize::from(prediction.class)], prediction))
    }
    pub fn explain(&self, sim: &Simulation) -> Result<Value> {
        let (input, prediction) = self.decide(sim)?;
        let state = features(sim)?;
        let mut path = Vec::new();
        let mut i = 0;
        while let Rule::Split {
            feature,
            threshold,
            right,
        } = self.classifier.rules()[i]
        {
            let k = usize::from(feature);
            let left = state[k] <= threshold;
            path.push(json!({"feature":POLICY_FEATURES[k],"value":state[k],"threshold":threshold,"at_most":left}));
            i = if left { i + 1 } else { right };
        }
        Ok(
            json!({"tick":sim.tick,"input":input,"leaf":prediction.leaf,"support":prediction.samples,
            "agreement":prediction.agreement,"path":path}),
        )
    }
    pub fn evaluate(&self, scene: &Scene, ticks: u32, record: bool) -> Result<Value> {
        self.run_evaluation(scene, ticks, record, Simulation::new(scene)?)
    }
    fn run_evaluation(
        &self,
        scene: &Scene,
        ticks: u32,
        record: bool,
        mut sim: Simulation,
    ) -> Result<Value> {
        require(
            (1..=MAX_REPLAY_TICKS).contains(&ticks),
            "evaluate requires 1..3600 ticks",
        )?;
        self.check(&sim)?;
        let mut events = Vec::new();
        let mut tape = record.then(Recorder::default);
        let mut leaves = std::collections::BTreeSet::new();
        let mut ambiguous = 0u32;
        for _ in 0..ticks {
            if sim.ended() {
                break;
            }
            let (input, prediction) = self.decide(&sim)?;
            if let Some(rec) = &mut tape {
                rec.record(input);
            }
            leaves.insert(prediction.leaf);
            ambiguous += u32::from(prediction.agreement < 1.);
            sim.step(input)?;
            append_cues(&mut events, &sim);
            if sim.faults().next().is_some() {
                break;
            }
        }
        let mut result = observation(&sim);
        result["revision"] = scene.revision().into();
        result["visited_leaves"] = leaves.len().into();
        result["ambiguous_ticks"] = ambiguous.into();
        result["events"] = Value::Array(events);
        result["passed"] =
            (sim.faults().next().is_none() && (!sim.has_goal() || sim.complete()) && !sim.failed())
                .into();
        if let Some(tape) = tape {
            result["replay"] = serde_json::to_value(tape.finish(scene, &sim)?)?;
        }
        Ok(result)
    }
}

impl Project {
    pub(crate) fn policy_command(&self, tool: &str, args: &Value) -> Result<Value> {
        match tool {
            "coach" => self.coach(Coach::deserialize(args)?),
            "learn" => {
                require(
                    args.get("replay").is_some() != args.get("replays").is_some(),
                    "provide replay or replays",
                )?;
                let demos: Vec<Replay> = match args.get("replays") {
                    Some(v) => serde_json::from_value(v.clone())?,
                    None => vec![serde_json::from_value(args["replay"].clone())?],
                };
                let depth = args
                    .get("depth")
                    .map(usize::deserialize)
                    .transpose()?
                    .unwrap_or(MAX_DEPTH);
                let (controller, report) =
                    Controller::train_with(&demos, depth, |_| self.instantiate())?;
                Ok(
                    json!({"revision":self.scene().revision(),"training":report,"policy":controller.export()}),
                )
            }
            "predict" => {
                let model = Controller::load(PolicyFile::deserialize(&args["policy"])?)?;
                let mut result = model.explain(&self.simulation)?;
                result["revision"] = self.scene().revision().into();
                Ok(result)
            }
            "evaluate" => {
                let model = Controller::load(PolicyFile::deserialize(&args["policy"])?)?;
                let ticks = args
                    .get("ticks")
                    .map(u32::deserialize)
                    .transpose()?
                    .unwrap_or(MAX_REPLAY_TICKS);
                let record = args
                    .get("record")
                    .map(bool::deserialize)
                    .transpose()?
                    .unwrap_or(false);
                if let Some(value) = args.get("patch") {
                    let draft = self.preview(&Patch::deserialize(value)?)?;
                    model.run_evaluation(draft.scene(), ticks, record, draft.instantiate()?)
                } else {
                    model.run_evaluation(self.scene(), ticks, record, self.instantiate()?)
                }
            }
            _ => Err(Error("unknown policy tool".into())),
        }
    }
}
