//! Ordered game documents for the native player, Studio and offline exports.
//! Only the active level owns a live simulation and GPU resources.
use crate::{Error, Project, Result, Simulation, require};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const MAX_LEVELS: usize = 32;
pub const MAX_GAME_BYTES: usize = 15 * 1024 * 1024;

/// Self-contained JSON with an ordered list of playable scenes. Use
/// [`GameFile::from_json`] to validate untrusted game documents before play.
#[derive(Debug, Clone, Serialize)]
pub struct GameFile {
    game: u8,
    title: String,
    levels: Vec<Level>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Level {
    key: String,
    scene: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireGame {
    game: u8,
    title: String,
    levels: Vec<Level>,
}

fn valid_key(key: &str) -> bool {
    (1..=48).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

impl GameFile {
    pub fn from_json(source: &str) -> Result<Self> {
        require(source.len() <= 16 * 1024 * 1024, "game exceeds 16 MiB")?;
        let wire: WireGame = serde_json::from_str(source.trim_start_matches('\u{feff}'))?;
        Self::checked(wire)
    }
    pub fn from_value(value: Value) -> Result<Self> {
        Self::checked(serde_json::from_value(value)?)
    }
    pub fn new(title: String, levels: Vec<(String, Value)>) -> Result<Self> {
        Self::checked(WireGame {
            game: 1,
            title,
            levels: levels
                .into_iter()
                .map(|(key, scene)| Level { key, scene })
                .collect(),
        })
    }
    fn checked(mut game: WireGame) -> Result<Self> {
        require(game.game == 1, "unsupported game format")?;
        require(
            !game.title.trim().is_empty()
                && game.title.len() <= 120
                && !game.title.chars().any(char::is_control),
            "game title must contain 1..120 bytes of printable text",
        )?;
        require(
            (1..=MAX_LEVELS).contains(&game.levels.len()),
            "a game needs 1..32 levels",
        )?;
        let mut keys = BTreeSet::new();
        let mut bytes = 0;
        for (i, level) in game.levels.iter_mut().enumerate() {
            require(
                valid_key(&level.key) && keys.insert(level.key.to_lowercase()),
                format!(
                    "level {} needs a unique key of 1..48 letters, digits, underscores or hyphens",
                    i + 1
                ),
            )?;
            let scene = serde_json::to_string(&level.scene)?;
            bytes += scene.len();
            require(
                bytes <= MAX_GAME_BYTES,
                "combined level data exceeds 15 MiB",
            )?;
            let p = Project::from_json(&scene)
                .map_err(|e| Error(format!("level {}: {e}", level.key)))?;
            // Preserve authored data at the same canonical precision as scene export.
            level.scene = p.snapshot()?;
        }
        let result = Self {
            game: 1,
            title: game.title,
            levels: game.levels,
        };
        require(
            result.to_json()?.len() <= MAX_GAME_BYTES,
            "expanded game exceeds 15 MiB",
        )?;
        Ok(result)
    }
    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string(self)?)
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn len(&self) -> usize {
        self.levels.len()
    }
    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }
    pub fn key(&self, index: usize) -> Option<&str> {
        self.levels.get(index).map(|l| l.key.as_str())
    }
    pub fn index_of(&self, key: &str) -> Option<usize> {
        self.levels.iter().position(|l| l.key == key)
    }
    pub fn scene(&self, index: usize) -> Option<&Value> {
        self.levels.get(index).map(|l| &l.scene)
    }
    pub fn open(&self, index: usize) -> Result<Project> {
        let level = self
            .levels
            .get(index)
            .ok_or_else(|| Error("unknown level index".into()))?;
        Project::from_json(&serde_json::to_string(&level.scene)?)
    }
    /// Compact summary. It is safe to display this without embedded assets.
    pub fn summary(&self) -> Value {
        json!({"title":self.title,"game":1,"levels":self.levels.iter().map(|l|
            json!({"key":l.key,"name":l.scene["name"],"nodes":l.scene["nodes"].as_array().map_or(0,Vec::len)}))
            .collect::<Vec<_>>()})
    }
    /// Read an ordinary scene or a game. A requested level is a stable key,
    /// independent of the current order of the levels.
    pub fn load(source: &str, key: Option<&str>) -> Result<(Project, Option<Campaign>)> {
        let source = source.trim_start_matches('\u{feff}');
        require(
            source.len() <= 16 * 1024 * 1024,
            "maximum document size is 16 MiB",
        )?;
        #[derive(Deserialize)]
        struct Header {
            #[serde(default)]
            game: Option<u8>,
        }
        if serde_json::from_str::<Header>(source)?.game.is_none() {
            require(
                key.is_none(),
                "--level requires a multi-level game document or directory",
            )?;
            return Ok((Project::from_json(source)?, None));
        }
        Self::from_json(source)?
            .select(key)
            .map(|(p, c)| (p, Some(c)))
    }

    /// Start a validated game without re-parsing the other levels.
    pub fn select(self, key: Option<&str>) -> Result<(Project, Campaign)> {
        let index = match key {
            None => 0,
            Some(key) => self
                .index_of(key)
                .ok_or_else(|| Error(format!("unknown level {key}")))?,
        };
        let stage = self.open(index)?;
        Ok((stage, Campaign::new(self, index)?))
    }
}

/// Portable best performance per completed level, in simulation ticks.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BestRun {
    pub score: u32,
    pub ticks: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub version: u8,
    pub title: String,
    pub keys: Vec<String>,
    pub level: usize,
    pub best: Vec<Option<BestRun>>,
}

/// Current chapter and best scores. A checkpoint restarts the selected level
/// at its authored pose. It never includes VM memory, paths or executable data.
pub struct Campaign {
    game: GameFile,
    progress: Checkpoint,
}
impl Campaign {
    pub fn new(game: GameFile, index: usize) -> Result<Self> {
        require(index < game.len(), "invalid starting level")?;
        let progress = Checkpoint {
            version: 1,
            title: game.title.clone(),
            level: index,
            keys: game.levels.iter().map(|l| l.key.clone()).collect(),
            best: vec![None; game.len()],
        };
        Ok(Self { game, progress })
    }
    pub fn game(&self) -> &GameFile {
        &self.game
    }
    pub fn index(&self) -> usize {
        self.progress.level
    }
    pub fn key(&self) -> &str {
        &self.progress.keys[self.index()]
    }
    pub fn has_next(&self) -> bool {
        self.index() + 1 < self.game.len()
    }
    pub fn checkpoint(&self) -> &Checkpoint {
        &self.progress
    }
    pub fn status(&self) -> Value {
        json!({"title":self.game.title,"level":self.index(),"key":self.key(),"count":self.game.len(),
            "has_next":self.has_next(),"best":self.progress.best,
            "score":self.progress.best.iter().flatten().map(|s|u64::from(s.score)).sum::<u64>()})
    }
    pub fn restore(&mut self, checkpoint: Checkpoint) -> Result<Project> {
        require(
            checkpoint.version == 1
                && checkpoint.title == self.game.title
                && checkpoint.keys == self.progress.keys
                && checkpoint.best.len() == self.game.len()
                && checkpoint.level < self.game.len()
                && checkpoint
                    .best
                    .iter()
                    .flatten()
                    .all(|b| b.ticks > 0 && b.ticks < 1 << 53),
            "checkpoint belongs to another game or is invalid",
        )?;
        let project = self.game.open(checkpoint.level)?;
        self.progress = checkpoint;
        Ok(project)
    }
    pub fn finish(&mut self, sim: &Simulation) -> bool {
        if !sim.complete() {
            return false;
        }
        let run = BestRun {
            ticks: sim.end_tick().unwrap_or(sim.tick),
            score: sim.score,
        };
        let i = self.index();
        let best = &mut self.progress.best[i];
        if best.is_none_or(|old| {
            run.score > old.score || run.score == old.score && run.ticks < old.ticks
        }) {
            *best = Some(run);
            true
        } else {
            false
        }
    }
    pub fn advance(&mut self, sim: &Simulation) -> Result<Project> {
        require(
            sim.complete() || !sim.has_goal() && !sim.failed(),
            "finish this level before advancing",
        )?;
        require(self.has_next(), "this is the final level")?;
        let project = self.game.open(self.index() + 1)?;
        self.finish(sim);
        self.progress.level += 1;
        Ok(project)
    }
    pub fn restart(&mut self) -> Result<Project> {
        let project = self.game.open(0)?;
        self.progress.level = 0;
        Ok(project)
    }
    /// Preserve progress for unchanged levels when a game folder is reloaded.
    pub fn inherit(&mut self, previous: &Self) {
        if self.game.title != previous.game.title {
            return;
        }
        for (i, level) in self.game.levels.iter().enumerate() {
            if let Some(old) = previous.game.index_of(&level.key)
                && previous.game.levels[old].scene == level.scene
            {
                self.progress.best[i] = previous.progress.best[old];
            }
        }
    }
}
