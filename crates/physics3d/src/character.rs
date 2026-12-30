//! A Y-up, query-based character controller. It has no hidden body or time
//! state. Games own gravity, input, jumping and ground-relative motion.
use crate::{BodyId, Capsule, CapsuleHit, PhysicsError, QueryFilter, World};
use glam::Vec3;

const SKIN: f32 = 0.00025;
const TINY: f32 = 1e-10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterController {
    pub radius: f32,
    /// Total height, including both hemispheres.
    pub height: f32,
    /// Maximum walkable inclination in radians from the horizontal.
    pub max_slope: f32,
    /// Maximum stair riser. Zero disables stepping.
    pub step_height: f32,
    /// Downward probe for grounded movement and descending stairs.
    pub snap: f32,
}

impl Default for CharacterController {
    fn default() -> Self {
        Self {
            radius: 0.32,
            height: 1.8,
            max_slope: 45f32.to_radians(),
            step_height: 0.3,
            snap: 0.18,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CharacterMotion {
    /// The position of the lowest point on the vertical capsule.
    pub feet: Vec3,
    pub ground: Option<BodyId>,
    pub ground_normal: Vec3,
    pub ceiling: Option<BodyId>,
    /// First obstacle that prevented the requested horizontal movement.
    pub wall: Option<BodyId>,
    pub stepped: bool,
    /// Net correction applied before moving to resolve initial overlaps.
    pub correction: Vec3,
}

impl CharacterController {
    pub fn validate(self) -> Result<(), PhysicsError> {
        if !(self.radius >= 0.001 && self.height >= self.radius * 2. && self.height.is_finite()) {
            return Err(PhysicsError::InvalidShape);
        }
        if !(0.0..=1.55334).contains(&self.max_slope)
            || !(0.0..=self.height).contains(&self.step_height)
            || !(0.0..=self.height).contains(&self.snap)
        {
            return Err(PhysicsError::InvalidSettings);
        }
        Ok(())
    }
    pub fn capsule(self, feet: Vec3) -> Capsule {
        Capsule {
            center: feet + Vec3::Y * (self.height * 0.5),
            arm: Vec3::Y * (self.height * 0.5 - self.radius),
            radius: self.radius,
        }
    }

    /// Move by `delta` in world space. Pass `grounded` from the previous tick
    /// to allow stepping and downhill snapping. Positive Y travel suppresses
    /// both so that jumping cleanly leaves the floor. Sensors are ignored.
    /// Dynamic bodies obstruct the capsule but receive no impulse.
    pub fn slide(
        self,
        world: &World,
        feet: Vec3,
        delta: Vec3,
        grounded: bool,
        filter: QueryFilter,
    ) -> Result<CharacterMotion, PhysicsError> {
        self.validate()?;
        if !feet.is_finite() || !delta.is_finite() || !delta.length_squared().is_finite() {
            return Err(PhysicsError::InvalidMotion);
        }
        let filter = QueryFilter {
            include_sensors: false,
            ..filter
        };
        let cast = |p: Vec3, vel: Vec3| {
            world.cast_capsule(self.capsule(p), vel, vel.length(), filter, true)
        };
        let slope = self.max_slope.cos();
        let mut pos = feet;
        for _ in 0..6 {
            let Some(h) = world
                .capsule_hits(self.capsule(pos), Vec3::Y, 0., filter, false)
                .filter(|h| h.depth > SKIN * 0.25)
                .max_by(|a, b| a.depth.total_cmp(&b.depth))
            else {
                break;
            };
            pos += h.normal * (h.depth + SKIN);
        }
        let mut result = CharacterMotion {
            feet: pos,
            ground: None,
            ground_normal: Vec3::Y,
            wall: None,
            ceiling: None,
            stepped: false,
            correction: pos - feet,
        };
        let can_step = grounded && delta.y <= 0.;
        let mut remaining = delta;
        for _ in 0..6 {
            if remaining.length_squared() < TINY {
                break;
            }
            let Some(hit) = cast(pos, remaining) else {
                pos += remaining;
                break;
            };
            let dir = remaining.normalize();
            let travel = (hit.distance - SKIN).max(0.);
            pos += dir * travel;
            remaining -= dir * travel;
            let n = hit.normal;
            if n.y >= slope {
                result.ground = Some(hit.body);
                result.ground_normal = n;
                // Follow the tangent plane at the requested horizontal speed.
                remaining.y -= remaining.dot(n).min(0.) / n.y;
            } else {
                if can_step
                    && !result.stepped
                    && self.step_height > 0.
                    && n.y >= -0.001
                    && let Some((p, land)) = self.step_over(pos, remaining, &cast)
                {
                    result.stepped = true;
                    pos = p;
                    result.ground = Some(land.body);
                    result.ground_normal = land.normal;
                    break;
                }
                if n.y < -0.01 && remaining.y > 0. {
                    result.ceiling = Some(hit.body);
                }
                if n.y.abs() < 0.9999 {
                    result.wall.get_or_insert(hit.body);
                }
                // Horizontal input may not push the capsule up steep faces.
                // Gravity can still slide it down the incline.
                let flat = Vec3::new(n.x, 0., n.z).normalize_or_zero();
                if n.y > 0. {
                    remaining -= flat * remaining.dot(flat).min(0.);
                }
                remaining -= n * remaining.dot(n).min(0.);
            }
        }
        let length = if can_step {
            self.snap.max(4. * SKIN)
        } else {
            4. * SKIN
        };
        if delta.y <= 0. && !result.stepped {
            // Verify floor support at the final position, even if this sweep
            // began on a floor that ends halfway along the path.
            result.ground = None;
            if let Some(h) = cast(pos, -Vec3::Y * length)
                && h.normal.y >= slope
            {
                result.ground = Some(h.body);
                result.ground_normal = h.normal;
                pos.y -= (h.distance - SKIN).max(0.);
            }
        }
        if !pos.is_finite() {
            return Err(PhysicsError::NumericalOverflow);
        }
        result.feet = pos;
        Ok(result)
    }

    fn step_over(
        self,
        p: Vec3,
        delta: Vec3,
        cast: &impl Fn(Vec3, Vec3) -> Option<CapsuleHit>,
    ) -> Option<(Vec3, CapsuleHit)> {
        let run = Vec3::new(delta.x, 0., delta.z);
        let dir = run.try_normalize()?;
        let lift = Vec3::Y * (self.step_height + 2. * SKIN);
        if cast(p, lift).is_some() || cast(p + lift, run).is_some() {
            return None;
        }
        let above = p + lift + run;
        let down = -Vec3::Y * (lift.y + SKIN * 2.);
        // If the next center still overhangs the riser, check the supporting
        // tread up to one radius ahead. Require a walkable landing and real
        // height gain. A tall vertical wall cannot pass the elevated sweep.
        let mut h = cast(above, down)?;
        if h.normal.y < self.max_slope.cos() {
            let probe = dir * (self.radius + SKIN * 2.);
            if cast(above, probe).is_some() {
                return None;
            }
            h = cast(above + probe, down)?;
        }
        if h.normal.y < self.max_slope.cos() || h.distance >= lift.y - SKIN {
            return None;
        }
        let next = above - Vec3::Y * (h.distance - SKIN).max(0.);
        if let Some(obstruction) = cast(above, next - above)
            && obstruction.distance + SKIN < h.distance
        {
            return None;
        }
        Some((next, h))
    }
}
