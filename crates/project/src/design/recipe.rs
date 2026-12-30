use crate::{Error, Result, require};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Garden,
    Forge,
    Ruins,
    Oasis,
}
impl Theme {
    pub fn flat(self) -> bool {
        matches!(self, Self::Garden | Self::Forge)
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Garden => "Fernwalk",
            Self::Forge => "Ember Vault",
            Self::Ruins => "Sky Keep",
            Self::Oasis => "Sun Temple",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LevelSize {
    Small,
    #[default]
    Medium,
    Large,
}
impl LevelSize {
    pub fn rooms(self) -> (usize, usize) {
        match self {
            Self::Small => (5, 4),
            Self::Medium => (7, 5),
            Self::Large => (9, 6),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    Short,
    #[default]
    Balanced,
    Long,
}

/// Bounds keep generation practical on the browser's main thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Recipe {
    pub theme: Theme,
    pub size: LevelSize,
    pub pace: Pace,
    pub seed: u32,
    pub pickups: u8,
    pub enemies: u8,
    pub seconds: u16,
}
impl Default for Recipe {
    fn default() -> Self {
        Self {
            theme: Theme::Garden,
            size: LevelSize::Medium,
            pace: Pace::Balanced,
            seed: 42,
            pickups: 5,
            enemies: 1,
            seconds: 0,
        }
    }
}
impl Recipe {
    pub fn validate(self) -> Result<()> {
        require((1..=12).contains(&self.pickups), "choose 1..12 pickups")?;
        require(self.enemies <= 5, "choose 0..5 enemies")?;
        require(
            self.seconds == 0 || (10..=600).contains(&self.seconds),
            "choose 10..600 seconds or 0 for no timer",
        )
    }

    /// Resolve a small, deterministic vocabulary. Explicit fields override
    /// the brief. Unknown prose has no authority to change the scene.
    pub fn from_args(args: &Value) -> Result<Self> {
        let mut fields = args
            .as_object()
            .ok_or_else(|| Error("expected generation options".into()))?
            .clone();
        let mut spec = Self::default();
        if let Some(value) = fields.remove("prompt") {
            let prompt = value
                .as_str()
                .ok_or_else(|| Error("prompt must be text".into()))?;
            require(prompt.len() <= 512, "generation prompt exceeds 512 bytes")?;
            if !prompt.trim().is_empty() {
                spec = Self::parse(prompt)?;
            }
        }
        let mut base = serde_json::to_value(spec)?;
        base.as_object_mut().unwrap().extend(fields);
        let result: Self = serde_json::from_value(base)?;
        result.validate()?;
        Ok(result)
    }

    fn parse(prompt: &str) -> Result<Self> {
        let mut recipe = Self::default();
        let text = prompt.to_ascii_lowercase();
        // Tokenizing punctuation must never turn a negative or fractional
        // constraint into a different, seemingly valid integer.
        for (i, ch) in text.char_indices() {
            if matches!(ch, '-' | '−' | '.' | ',')
                && text[i + ch.len_utf8()..].starts_with(|c: char| c.is_ascii_digit())
                && (matches!(ch, '-' | '−' | '.')
                    || text[..i].ends_with(|c: char| c.is_ascii_digit()))
            {
                return Err(Error(
                    "use nonnegative whole numbers for counts and seconds".into(),
                ));
            }
        }
        let words = text
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>();
        let mut known = false;
        let mut dimensions = None;
        let mut explicit_theme = false;
        for (i, word) in words.iter().copied().enumerate() {
            let prev = if i == 0 { "" } else { words[i - 1] };
            let count = match prev {
                "no" | "zero" => Some(0),
                "one" | "a" => Some(1),
                "two" => Some(2),
                "three" => Some(3),
                "four" => Some(4),
                "five" => Some(5),
                "six" => Some(6),
                "seven" => Some(7),
                "eight" => Some(8),
                "nine" => Some(9),
                "ten" => Some(10),
                "eleven" => Some(11),
                "twelve" => Some(12),
                n if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => Some(
                    n.parse::<u16>()
                        .map_err(|_| Error("count exceeds range".into()))?,
                ),
                _ => None,
            };
            let theme = match word {
                "garden" | "forest" | "woodland" | "meadow" => Some(Theme::Garden),
                "forge" | "lava" | "volcano" | "volcanic" => Some(Theme::Forge),
                "ruins" | "ruin" | "castle" | "keep" => Some(Theme::Ruins),
                "desert" | "oasis" | "sand" | "temple" => Some(Theme::Oasis),
                _ => None,
            };
            if let Some(t) = theme {
                require(
                    !explicit_theme || recipe.theme == t,
                    "choose a single theme",
                )?;
                recipe.theme = t;
                explicit_theme = true;
                known = true;
                continue;
            }
            match word {
                "2d" | "3d" => {
                    require(
                        dimensions.is_none_or(|flat| flat == (word == "2d")),
                        "choose 2D or 3D",
                    )?;
                    dimensions = Some(word == "2d");
                }
                "small" | "compact" | "tiny" => recipe.size = LevelSize::Small,
                "medium" => recipe.size = LevelSize::Medium,
                "large" | "big" => recipe.size = LevelSize::Large,
                "short" | "quick" => recipe.pace = Pace::Short,
                "balanced" => recipe.pace = Pace::Balanced,
                "long" | "winding" => recipe.pace = Pace::Long,
                "pickup" | "pickups" | "star" | "stars" | "gem" | "gems" | "crystal"
                | "crystals" | "coin" | "coins" | "shard" | "shards"
                    if count.is_some() =>
                {
                    recipe.pickups = u8::try_from(count.unwrap())
                        .map_err(|_| Error("choose 1..12 pickups".into()))?;
                }
                "enemy" | "enemies" | "guards" | "guard" | "patrol" | "patrols" | "sentry"
                | "sentries" | "drones" | "drone" | "hazards"
                    if count.is_some() =>
                {
                    recipe.enemies = u8::try_from(count.unwrap())
                        .map_err(|_| Error("choose 0..5 enemies".into()))?;
                }
                "seconds" | "second" | "sec" if count.is_some() => recipe.seconds = count.unwrap(),
                "untimed" | "timeless" => recipe.seconds = 0,
                "peaceful" | "safe" => recipe.enemies = 0,
                _ => continue,
            }
            known = true;
        }
        require(
            known,
            "try a size, a theme (garden, forge, ruins, oasis), a pickup count or a time limit",
        )?;
        if let Some(flat) = dimensions {
            if !explicit_theme {
                recipe.theme = if flat { Theme::Garden } else { Theme::Ruins };
            }
            require(
                flat == recipe.theme.flat(),
                "garden and forge are 2D. Ruins and oasis are 3D",
            )?;
        }
        Ok(recipe)
    }
}
