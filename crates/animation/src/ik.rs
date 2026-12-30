use glam::{Quat, Vec3};

use crate::{AnimationError, Interpolate, Result, Skeleton, Transform, weight};

/// Model-space positions after applying the IK weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IkSolution {
    pub middle: Vec3,
    pub tip: Vec3,
    /// Geometric reachability at full weight.
    pub reachable: bool,
}

impl Skeleton {
    /// Aim a tip's parent and grandparent at a model-space target. The pole is a model-space
    /// point on the desired bend side. Out-of-reach goals clamp to the nearest reachable
    /// distance. A collinear pole falls back to the current bend or a stable perpendicular.
    ///
    /// Ancestors through the middle joint need positive uniform scale. Only the upper
    /// and middle joint rotations change, leaving lengths and local tip orientation intact.
    pub fn solve_two_bone_ik(
        &self,
        pose: &mut [Transform],
        tip: usize,
        target: Vec3,
        pole: Vec3,
        amount: f32,
    ) -> Result<IkSolution> {
        self.check_pose(pose)?;
        weight(amount)?;
        if !target.is_finite() || !pole.is_finite() {
            return Err(AnimationError::InvalidValue);
        }
        let mid = self
            .joint(tip)?
            .parent
            .ok_or(AnimationError::DegenerateBone)?;
        let upper = self.joints()[mid]
            .parent
            .ok_or(AnimationError::DegenerateBone)?;

        // Accumulate only this chain's ancestors. Work in the upper parent's axes,
        // keeping all lengths in model-space units.
        let mut origin = pose[upper].translation;
        let mut rotation = Quat::IDENTITY;
        let mut scale = uniform_scale(pose, upper)?;
        let mut next = self.joints()[upper].parent;
        while let Some(i) = next {
            let joint = pose[i];
            let factor = uniform_scale(pose, i)?;
            origin = joint.translation + joint.rotation * (origin * factor);
            rotation = (joint.rotation * rotation).normalize();
            scale *= factor;
            next = self.joints()[i].parent;
        }
        let a = pose[mid].translation * scale;
        let b = pose[tip].translation * (scale * uniform_scale(pose, mid)?);
        let (l1, l2) = (a.length(), b.length());
        if l1 <= 0.0 || l2 <= 0.0 || !(l1 + l2).is_finite() {
            return Err(AnimationError::DegenerateBone);
        }
        let goal = rotation.conjugate() * (target - origin);
        let hint = rotation.conjugate() * (pole - origin);
        let distance = goal.length();
        if !distance.is_finite() || !hint.is_finite() {
            return Err(AnimationError::InvalidValue);
        }

        let first = pose[upper].rotation * a;
        let second = pose[mid].rotation * b;
        let axis = goal
            .try_normalize()
            .unwrap_or_else(|| (first + pose[upper].rotation * second).normalize_or(first / l1));
        let project = |v: Vec3| {
            let perpendicular = v - axis * axis.dot(v);
            if perpendicular.length_squared() <= v.length_squared() * 1e-12 {
                None
            } else {
                perpendicular.try_normalize()
            }
        };
        let bend = project(hint)
            .or_else(|| project(first))
            .unwrap_or_else(|| axis.any_orthonormal_vector());

        let near = (l1 - l2).abs();
        let far = l1 + l2;
        let d = distance.clamp(near, far);
        // The foot of the elbow's perpendicular follows from the cosine rule.
        let along = if d == 0.0 {
            0.0
        } else if d == far {
            l1
        } else if d == near {
            l1.copysign(l1 - l2)
        } else {
            let (a, b, r) = (l1 as f64, l2 as f64, d as f64);
            (((a - b) * (a + b) + r * r) / (2.0 * r)) as f32
        };
        let height = ((l1 - along) * (l1 + along)).max(0.0).sqrt();
        let desired_first = axis * along + bend * height;
        let desired_second = axis * (d - along) - bend * height;

        let swing = |from: Vec3, to: Vec3| -> Result<Quat> {
            let from = from.try_normalize().ok_or(AnimationError::DegenerateBone)?;
            let to = to.try_normalize().ok_or(AnimationError::DegenerateBone)?;
            // Dot can round to +/-1 while the cross still resolves a small correction.
            let dot = from.dot(to);
            if dot.abs() > 0.99 {
                let cross = from.cross(to);
                if let Some(axis) = cross.try_normalize() {
                    return Ok(Quat::from_axis_angle(axis, cross.length().atan2(dot)));
                }
            }
            Ok(Quat::from_rotation_arc(from, to))
        };
        let high = (swing(first, desired_first)? * pose[upper].rotation).normalize();
        let low =
            (swing(second, high.conjugate() * desired_second)? * pose[mid].rotation).normalize();
        let high = pose[upper].rotation.interpolate(high, amount);
        let low = pose[mid].rotation.interpolate(low, amount);
        let middle = origin + rotation * (high * a);
        let end = middle + rotation * (high * (low * b));
        if !middle.is_finite() || !end.is_finite() {
            return Err(AnimationError::InvalidValue);
        }
        pose[upper].rotation = high;
        pose[mid].rotation = low;
        Ok(IkSolution {
            middle,
            tip: end,
            reachable: distance >= near && distance <= far,
        })
    }
}

fn uniform_scale(pose: &[Transform], i: usize) -> Result<f32> {
    let s = pose[i].scale;
    if s.x <= 0.0 || s.x != s.y || s.x != s.z {
        Err(AnimationError::UnsupportedScale(i))
    } else {
        Ok(s.x)
    }
}
