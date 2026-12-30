use glam::{Mat4, Quat, Vec3};

use crate::{AnimationError, Interpolate, Result, weight};

/// Joint-local translation, unit quaternion rotation and scale, applied in S, R, T order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Transform {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    pub fn from_translation(translation: Vec3) -> Self {
        Self {
            translation,
            ..Self::IDENTITY
        }
    }

    /// Requires a unit rotation.
    pub fn matrix(self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Interpolate for Transform {
    fn is_valid(self) -> bool {
        self.translation.is_finite() && self.rotation.is_normalized() && self.scale.is_finite()
    }

    fn interpolate(self, end: Self, t: f32) -> Self {
        Self {
            translation: self.translation.lerp(end.translation, t),
            rotation: self.rotation.interpolate(end.rotation, t),
            scale: self.scale.lerp(end.scale, t),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub rest: Transform,
}

impl Joint {
    pub fn new(name: impl Into<String>, parent: Option<usize>, rest: Transform) -> Self {
        Self {
            name: name.into(),
            parent,
            rest,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerMode {
    /// Interpolate toward the supplied local pose.
    Override,
    /// Add local translation/scale differences from rest and postmultiply the rotation delta.
    Additive,
}

/// Joint indices stay in authored order. Evaluation follows a precomputed topological order.
#[derive(Clone, Debug)]
pub struct Skeleton {
    joints: Vec<Joint>,
    order: Vec<usize>,
    inverse_bind: Vec<Mat4>,
}

impl Skeleton {
    /// Derive inverse bind matrices from the rest pose. Multiple roots are supported.
    pub fn new(joints: Vec<Joint>) -> Result<Self> {
        let mut rig = Self::build(joints)?;
        let mut matrices = vec![Mat4::IDENTITY; rig.len()];
        rig.global_matrices(&rig.rest_pose(), &mut matrices)?;
        for (index, matrix) in matrices.iter_mut().enumerate() {
            check_bind(index, *matrix)?;
            *matrix = matrix.inverse();
            if !matrix.is_finite() {
                return Err(AnimationError::InvalidBind(index));
            }
        }
        rig.inverse_bind = matrices;
        Ok(rig)
    }

    /// Supply mesh-to-joint bind matrices in the same index order as the joints.
    pub fn with_inverse_bind(joints: Vec<Joint>, inverse_bind: Vec<Mat4>) -> Result<Self> {
        let mut rig = Self::build(joints)?;
        rig.check_len(inverse_bind.len())?;
        for (index, &matrix) in inverse_bind.iter().enumerate() {
            check_bind(index, matrix)?;
        }
        rig.inverse_bind = inverse_bind;
        Ok(rig)
    }

    fn build(joints: Vec<Joint>) -> Result<Self> {
        let n = joints.len();
        if n == 0 {
            return Err(AnimationError::Empty("skeleton"));
        }
        // Walk parent links iteratively, including when children precede their parents.
        let mut order = Vec::with_capacity(n);
        let mut visited = vec![0_u8; n];
        let mut path = Vec::new();
        for start in 0..n {
            let mut next = Some(start);
            while let Some(i) = next {
                let joint = joints.get(i).ok_or(AnimationError::InvalidJoint(i))?;
                match visited[i] {
                    1 => return Err(AnimationError::CyclicHierarchy(i)),
                    2 => break,
                    _ => {}
                }
                if !joint.rest.is_valid() {
                    return Err(AnimationError::InvalidBind(i));
                }
                path.push(i);
                visited[i] = 1;
                next = joint.parent;
            }
            while let Some(i) = path.pop() {
                order.push(i);
                visited[i] = 2;
            }
        }
        Ok(Self {
            joints,
            order,
            inverse_bind: Vec::new(),
        })
    }

    pub fn len(&self) -> usize {
        self.joints.len()
    }

    pub fn is_empty(&self) -> bool {
        self.joints.is_empty()
    }

    pub fn joints(&self) -> &[Joint] {
        &self.joints
    }

    pub fn inverse_bind(&self) -> &[Mat4] {
        &self.inverse_bind
    }

    pub fn joint_index(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|joint| joint.name == name)
    }

    pub fn rest_pose(&self) -> Vec<Transform> {
        self.joints.iter().map(|joint| joint.rest).collect()
    }

    pub(crate) fn joint(&self, i: usize) -> Result<&Joint> {
        self.joints.get(i).ok_or(AnimationError::InvalidJoint(i))
    }

    pub(crate) fn check_len(&self, actual: usize) -> Result<()> {
        if actual != self.len() {
            Err(AnimationError::Length {
                expected: self.len(),
                actual,
            })
        } else {
            Ok(())
        }
    }

    pub(crate) fn check_pose(&self, pose: &[Transform]) -> Result<()> {
        self.check_len(pose.len())?;
        if pose.iter().all(|t| t.is_valid()) {
            Ok(())
        } else {
            Err(AnimationError::InvalidValue)
        }
    }

    /// Write joint-to-model matrices into a reusable buffer. Preserves inherited shear.
    pub fn global_matrices(&self, pose: &[Transform], out: &mut [Mat4]) -> Result<()> {
        self.check_len(out.len())?;
        self.check_pose(pose)?;
        for &i in &self.order {
            let local = pose[i].matrix();
            out[i] = match self.joints[i].parent {
                None => local,
                Some(parent) => out[parent] * local,
            };
            if !out[i].is_finite() {
                return Err(AnimationError::InvalidValue);
            }
        }
        Ok(())
    }

    /// Write `global * inverse_bind` per joint. The output buffer doubles as scratch space.
    pub fn skinning_matrices(&self, pose: &[Transform], out: &mut [Mat4]) -> Result<()> {
        self.global_matrices(pose, out)?;
        for (matrix, bind) in out.iter_mut().zip(&self.inverse_bind) {
            *matrix *= *bind;
            if !matrix.is_finite() {
                return Err(AnimationError::InvalidValue);
            }
        }
        Ok(())
    }

    /// Blend one local layer into a pose. The optional per-joint weights multiply `amount`.
    pub fn blend_layer(
        &self,
        pose: &mut [Transform],
        layer: &[Transform],
        mode: LayerMode,
        amount: f32,
        mask: Option<&[f32]>,
    ) -> Result<()> {
        weight(amount)?;
        self.check_pose(pose)?;
        self.check_pose(layer)?;
        if let Some(mask) = mask {
            self.check_len(mask.len())?;
            for &w in mask {
                weight(w)?;
            }
        }
        for (i, base) in pose.iter_mut().enumerate() {
            let w = amount * mask.map_or(1.0, |m| m[i]);
            if w == 0.0 {
                continue;
            }
            let target = layer[i];
            match mode {
                LayerMode::Override => *base = base.interpolate(target, w),
                LayerMode::Additive => {
                    let rest = self.joints[i].rest;
                    let delta = (rest.rotation.conjugate() * target.rotation).normalize();
                    base.translation += (target.translation - rest.translation) * w;
                    base.scale += (target.scale - rest.scale) * w;
                    base.rotation =
                        (base.rotation * Quat::IDENTITY.interpolate(delta, w)).normalize();
                    if !base.is_valid() {
                        return Err(AnimationError::InvalidValue);
                    }
                }
            }
        }
        Ok(())
    }
}

fn check_bind(index: usize, matrix: Mat4) -> Result<()> {
    let determinant = matrix.determinant();
    if !matrix.is_finite() || !determinant.is_finite() || determinant == 0.0 {
        return Err(AnimationError::InvalidBind(index));
    }
    Ok(())
}
