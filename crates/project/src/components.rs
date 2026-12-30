use crate::{Error, Node, Result, require};
use glam::{Vec2, Vec3, Vec4};
use serde::{
    Deserialize, Deserializer,
    de::{self, DeserializeOwned},
};
use std::str::FromStr;

pub(crate) fn read<T: DeserializeOwned>(n: &Node, key: &str) -> Result<Option<T>> {
    n.components
        .get(key)
        .map(|v| {
            require(
                v.is_object(),
                format!("node {} {key} must be a JSON object", n.id),
            )?;
            T::deserialize(v).map_err(|e| Error(format!("node {} ({}) {key}: {e}", n.id, n.name)))
        })
        .transpose()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub Vec3);
impl Default for Color {
    fn default() -> Self {
        Self(Vec3::ONE)
    }
}
impl Color {
    pub fn rgb(n: u32) -> Self {
        Self(
            Vec3::new(
                ((n >> 16) & 255) as f32,
                ((n >> 8) & 255) as f32,
                (n & 255) as f32,
            ) / 255.,
        )
    }
    pub fn rgba(self, alpha: f32) -> Vec4 {
        self.0.extend(alpha)
    }
}
impl FromStr for Color {
    type Err = &'static str;
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        let digits = s.strip_prefix('#').unwrap_or(s);
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("expected a six-digit RGB color");
        }
        u32::from_str_radix(digits, 16)
            .map(Self::rgb)
            .map_err(|_| "invalid color")
    }
}
impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(de::Error::custom)
    }
}
impl serde::Serialize for Color {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let [r, g, b] = self
            .0
            .to_array()
            .map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
        serializer.serialize_str(&format!("#{r:02x}{g:02x}{b:02x}"))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Dimension {
    #[serde(rename = "2d")]
    Two,
    #[default]
    #[serde(rename = "3d")]
    Three,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Environment {
    pub mode: Dimension,
    pub sky: Color,
    pub horizon: Color,
    pub ambient: Color,
    pub sun: Color,
    pub strength: f32,
    pub sun_direction: Vec3,
    pub shadows: bool,
    pub fog: f32,
    pub target: Vec3,
    /// Initial camera in degrees. Distance is in world units.
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    /// Vertical extent of orthographic camera. Zero requests perspective.
    pub span: f32,
    /// Minimum horizontal framing at the initial 2D zoom. Zero uses a 1.32 ratio.
    pub width: f32,
    /// In tall 2D game views, follow the player within the authored width.
    /// Zero keeps the regular camera framing.
    pub portrait_width: f32,
    pub gravity: f32,
    pub stars: bool,
    /// Draw layered mountain silhouettes behind a 2D level.
    pub mountains: bool,
    /// Track the player in play mode. Zero damping snaps to the target.
    pub follow: bool,
    pub radar: bool,
    pub follow_offset: Vec3,
    pub damping: f32,
    pub grid: bool,
    pub bloom: f32,
    pub threshold: f32,
    pub exposure: f32,
    pub saturation: f32,
    pub contrast: f32,
    pub vignette: f32,
    pub fringe: f32,
    pub pixel_size: u32,
}
impl Default for Environment {
    fn default() -> Self {
        Self {
            mode: Dimension::Three,
            sky: Color::rgb(0x7ab7e2),
            horizon: Color::rgb(0xe6f3f1),
            sun: Color::rgb(0xffebcb),
            ambient: Color::rgb(0x8795ac),
            strength: 3.4,
            sun_direction: Vec3::new(0.52, -1., -0.47),
            shadows: true,
            fog: 0.,
            target: Vec3::ZERO,
            yaw: 32.,
            pitch: 30.,
            distance: 21.,
            span: 0.,
            width: 0.,
            portrait_width: 0.,
            gravity: 9.81,
            stars: false,
            mountains: false,
            follow: false,
            radar: false,
            follow_offset: Vec3::ZERO,
            damping: 8.,
            grid: false,
            bloom: 0.,
            threshold: 0.68,
            exposure: 0.,
            saturation: 1.,
            contrast: 1.,
            vignette: 0.,
            fringe: 0.,
            pixel_size: 1,
        }
    }
}
impl Environment {
    pub(crate) fn validate(self) -> Result<()> {
        require(
            (0.0..=4.).contains(&self.bloom)
                && (0.0..=1.).contains(&self.threshold)
                && (-4.0..=4.).contains(&self.exposure)
                && (0.0..=3.).contains(&self.saturation)
                && (0.0..=3.).contains(&self.contrast)
                && (0.0..=1.).contains(&self.vignette)
                && (0.0..=8.).contains(&self.fringe)
                && (1..=64).contains(&self.pixel_size),
            "invalid post-processing parameters",
        )?;
        require(
            self.target.is_finite()
                && (0.0..=100.).contains(&self.damping)
                && self.follow_offset.is_finite()
                && self.follow_offset.abs().max_element() <= 1e5
                && self.target.abs().max_element() <= 1e5
                && self.sun_direction.try_normalize().is_some()
                && (0.0..=100.).contains(&self.strength)
                && (0.0..=10.).contains(&self.fog)
                && (0.1..=10000.).contains(&self.distance)
                && (0.0..=10000.).contains(&self.span)
                && (0.0..=10000.).contains(&self.width)
                && (self.portrait_width == 0. || (0.1..=10000.).contains(&self.portrait_width))
                && (-89.9..=89.9).contains(&self.pitch)
                && (-3600.0..=3600.).contains(&self.yaw)
                && (-1000.0..=1000.).contains(&self.gravity),
            "invalid world camera, lighting or gravity",
        )?;
        require(
            self.span == 0. || self.span >= 0.01,
            "orthographic span must be zero or at least 0.01",
        )
    }
    pub fn is_2d(self) -> bool {
        self.mode == Dimension::Two
    }
    pub fn planar(self, position: Vec3) -> Vec2 {
        if self.is_2d() {
            position.truncate()
        } else {
            Vec2::new(position.x, position.z)
        }
    }
    pub fn lift(self, v: Vec2) -> Vec3 {
        if self.is_2d() {
            v.extend(0.)
        } else {
            Vec3::new(v.x, 0., v.y)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Cube,
    Sphere,
    Plane,
    Cylinder,
    Cone,
    Torus,
    Capsule,
    Crystal,
    Island,
    Sea,
    Lighthouse,
    Cabin,
    Pine,
    Rock,
    Dock,
    Sailboat,
    Cloud,
    Pilot,
    Drone,
    Meadow,
    Archipelago,
    Bridge,
    Windmill,
    Crate,
    Flower,
    Buoy,
    Iris,
    Halo,
    Pylon,
    Conduit,
    Cell,
    Cradle,
    Chevrons,
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MeshStyle {
    pub shape: Shape,
    pub color: Color,
    pub opacity: f32,
    pub metallic: f32,
    pub roughness: f32,
    pub glow: f32,
    pub unlit: bool,
    pub cast: bool,
    pub receive: bool,
}
impl Default for MeshStyle {
    fn default() -> Self {
        Self {
            shape: Shape::Cube,
            color: Color::default(),
            opacity: 1.,
            metallic: 0.,
            roughness: 0.72,
            glow: 0.,
            unlit: false,
            cast: true,
            receive: true,
        }
    }
}
impl MeshStyle {
    pub(crate) fn validate(self) -> Result<()> {
        require(
            [self.opacity, self.metallic, self.roughness]
                .iter()
                .all(|x| (0.0..=1.).contains(x))
                && (0.0..=100.).contains(&self.glow),
            "expected opacity, metallic and roughness in 0..1, glow in 0..100",
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Glyph {
    #[default]
    Rect,
    Disc,
    Star,
    Ship,
    Asteroid,
    Orb,
    Planet,
    Gate,
    Hexagon,
    Comet,
    Scout,
    Deck,
    Bulkhead,
    Field,
    Relay,
    Airlock,
    Rover,
    Cargo,
    Sentry,
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteStyle {
    pub shape: Glyph,
    pub color: Color,
    pub opacity: f32,
    pub layer: i16,
}
impl Default for SpriteStyle {
    fn default() -> Self {
        Self {
            shape: Glyph::Rect,
            color: Color::default(),
            opacity: 1.,
            layer: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Lamp {
    pub color: Color,
    pub intensity: f32,
    pub range: f32,
}
impl Default for Lamp {
    fn default() -> Self {
        Self {
            color: Color::default(),
            intensity: 12.,
            range: 8.,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Motion {
    pub spin: Vec3,
    pub bob: f32,
    pub rate: f32,
    pub phase: f32,
}
impl Default for Motion {
    fn default() -> Self {
        Self {
            spin: Vec3::ZERO,
            bob: 0.,
            rate: 2.,
            phase: 0.,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BodyType {
    Fixed,
    #[default]
    Dynamic,
    Kinematic,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Collider {
    #[default]
    Box,
    Sphere,
    Capsule,
    Plane,
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RigidBody {
    pub kind: BodyType,
    pub shape: Collider,
    pub mass: f32,
    pub friction: f32,
    pub restitution: f32,
    pub velocity: Vec3,
    pub angular_velocity: Vec3,
    pub gravity_scale: f32,
    pub sensor: bool,
}
impl Default for RigidBody {
    fn default() -> Self {
        Self {
            kind: BodyType::Dynamic,
            shape: Collider::Box,
            mass: 1.,
            friction: 0.6,
            restitution: 0.32,
            velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            gravity_scale: 1.,
            sensor: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Movement {
    #[default]
    Free,
    Platform,
    Walk,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Player {
    pub movement: Movement,
    pub speed: f32,
    pub radius: f32,
    pub bounds: Vec4,
    pub face_direction: bool,
    pub jump_speed: f32,
    pub acceleration: f32,
    pub fall_speed: f32,
    /// Total capsule height in world units for 3D walking.
    pub height: f32,
    pub eye_height: f32,
    pub step_height: f32,
    pub ground_snap: f32,
    /// Walkable slope and initial camera angles in degrees.
    pub max_slope: f32,
    pub view_yaw: f32,
    pub view_pitch: f32,
    pub view_fov: f32,
    /// Zero puts the camera at eye height. Positive values pull it back.
    pub view_distance: f32,
    pub respawn_y: f32,
}
impl Default for Player {
    fn default() -> Self {
        Self {
            movement: Movement::Free,
            speed: 4.,
            radius: 0.3,
            bounds: Vec4::new(-10., -10., 10., 10.),
            face_direction: true,
            jump_speed: 10.,
            acceleration: 48.,
            fall_speed: 21.,
            height: 1.8,
            eye_height: 1.59,
            step_height: 0.32,
            ground_snap: 0.26,
            max_slope: 46.,
            view_yaw: 0.,
            view_pitch: 0.,
            view_fov: 69.,
            view_distance: 0.,
            respawn_y: -12.,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pickup {
    pub radius: f32,
    pub value: u32,
}
impl Default for Pickup {
    fn default() -> Self {
        Self {
            radius: 0.55,
            value: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Blocker {
    pub radius: f32,
    /// Positive values select an axis-aligned box in the movement plane.
    /// Both zero selects a disk. Dimensions are in world units.
    pub half_extents: Vec2,
}
impl Default for Blocker {
    fn default() -> Self {
        Self {
            radius: 0.55,
            half_extents: Vec2::ZERO,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hazard {
    pub radius: f32,
    pub penalty: u32,
}
impl Default for Hazard {
    fn default() -> Self {
        Self {
            radius: 0.5,
            penalty: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Behavior {
    #[default]
    Follow,
    Flee,
    Patrol,
    Hunt,
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Agent {
    pub behavior: Behavior,
    pub speed: f32,
    pub radius: f32,
    pub distance: f32,
}
impl Default for Agent {
    fn default() -> Self {
        Self {
            behavior: Behavior::Follow,
            speed: 2.6,
            radius: 2.,
            distance: 1.3,
        }
    }
}
/// A Rust source module and the compiled WebAssembly shipped to all targets.
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    pub source: String,
    #[serde(default)]
    pub wasm: String,
    #[serde(default)]
    pub params: [f32; 8],
}
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub format: String,
    /// Inline Base64, resolved at the rendering boundary.
    pub data: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClipSource {
    #[default]
    Click,
    Impact,
    Laser,
    Wav,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SoundTrigger {
    #[default]
    Start,
    Loop,
    Pickup,
    Hurt,
    Ping,
    Activate,
    Failed,
    Complete,
}

/// The WAV payload lives on the scene node. Simulations only need its settings.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SoundSource {
    pub clip: ClipSource,
    pub trigger: SoundTrigger,
    pub volume: f32,
    pub pitch: f32,
    pub pan: f32,
    pub spatial: bool,
    pub near: f32,
    pub far: f32,
    pub own_events: bool,
    pub enabled: bool,
    #[serde(rename = "data")]
    _data: Option<de::IgnoredAny>,
}
impl Default for SoundSource {
    fn default() -> Self {
        Self {
            clip: ClipSource::Click,
            trigger: SoundTrigger::Start,
            volume: 0.65,
            pitch: 1.,
            pan: 0.,
            spatial: false,
            near: 1.,
            far: 18.,
            own_events: false,
            enabled: true,
            _data: None,
        }
    }
}
impl SoundSource {
    pub(crate) fn validate(self, node: &Node) -> Result<()> {
        require(
            (0. ..=4.).contains(&self.volume)
                && (0.125..=8.).contains(&self.pitch)
                && (-1. ..=1.).contains(&self.pan)
                && (0. ..=1e5).contains(&self.near)
                && (0.001..=1e5).contains(&self.far)
                && self.near < self.far,
            "invalid audio gain, pitch, pan or attenuation range",
        )?;
        let data = node.components["audio"].get("data");
        match self.clip {
            ClipSource::Wav => require(
                data.and_then(serde_json::Value::as_str)
                    .is_some_and(|s| !s.is_empty() && s.len() <= 12 * 1024 * 1024),
                "WAV requires up to 9 MiB of base64-encoded audio",
            ),
            _ => require(data.is_none(), "embedded data requires clip wav"),
        }
    }
}
