use crate::{AudioError, Frame, SILENCE, require};
use glam::{Quat, Vec2, Vec3};

/// Optional position and linear attenuation of a point source. The gain is
/// unity up to `near` and zero at `far`. Require `0 <= near < far`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Spatial {
    /// Preserve the original stereo field and apply only balance.
    #[default]
    None,
    /// Screen space in pixels, +Y down.
    Point2 {
        /// Emitter location.
        position: Vec2,
        /// Full-volume radius in pixels.
        near: f32,
        /// Inaudible radius in pixels.
        far: f32,
    },
    /// Right-handed world space in meters, +Y up.
    Point3 {
        /// Emitter location.
        position: Vec3,
        /// Full-volume radius in meters.
        near: f32,
        /// Inaudible radius in meters.
        far: f32,
    },
}

impl Spatial {
    pub(crate) fn validate(self) -> Result<(), AudioError> {
        let (finite, near, far) = match self {
            Self::None => return Ok(()),
            Self::Point2 {
                position,
                near,
                far,
            } => (position.is_finite(), near, far),
            Self::Point3 {
                position,
                near,
                far,
            } => (position.is_finite(), near, far),
        };
        require(finite, "emitter position")?;
        require(
            near >= 0.0 && near < far && far.is_finite(),
            "attenuation radii",
        )
    }
}

pub(crate) struct Listeners {
    pos2: Vec2,
    right2: Vec2,
    pos3: Vec3,
    right3: Vec3,
}

impl Default for Listeners {
    fn default() -> Self {
        Self {
            pos2: Vec2::ZERO,
            right2: Vec2::X,
            pos3: Vec3::ZERO,
            right3: Vec3::X,
        }
    }
}

impl Listeners {
    pub(crate) fn set_2d(&mut self, position: Vec2, angle: f32) -> Result<(), AudioError> {
        require(position.is_finite() && angle.is_finite(), "2D listener")?;
        self.pos2 = position;
        self.right2 = Vec2::from_angle(angle);
        Ok(())
    }

    pub(crate) fn set_3d(&mut self, position: Vec3, rotation: Quat) -> Result<(), AudioError> {
        let length = rotation.length();
        require(position.is_finite() && length.is_normal(), "3D listener")?;
        self.pos3 = position;
        self.right3 = rotation.normalize() * Vec3::X;
        Ok(())
    }

    pub(crate) fn gains(&self, spatial: Spatial, pan: f32) -> Frame {
        let (distance, lateral, near, far) = match spatial {
            Spatial::None => return balance(pan),
            Spatial::Point2 {
                position,
                near,
                far,
            } => {
                let offset = position - self.pos2;
                (offset.length(), offset.dot(self.right2), near, far)
            }
            Spatial::Point3 {
                position,
                near,
                far,
            } => {
                let offset = position - self.pos3;
                (offset.length(), offset.dot(self.right3), near, far)
            }
        };
        if distance >= far || !distance.is_finite() {
            return SILENCE;
        }
        let gain = 1.0 - (distance - near).max(0.0) / (far - near);
        // Gradually center sources crossing the listener, even from the side.
        let side = lateral / distance.max(near).max(f32::EPSILON);
        balance((pan + side).clamp(-1.0, 1.0)).map(|v| v * gain)
    }
}

// Unity at center, attenuate only the opposite channel.
fn balance(pan: f32) -> Frame {
    [(1.0 - pan.max(0.0)).sqrt(), (1.0 + pan.min(0.0)).sqrt()]
}
