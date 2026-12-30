use glam::{Mat4, Quat, Vec3};

use crate::{
    AnimationError, Ease, Interpolate, Marker, Playback, Playhead, Result, Skeleton, Step,
    Timeline, Track, TrackCursor, Transform, duration, time,
};

/// Sparse channels for one joint. Omitted components sample the skeleton's rest pose.
#[derive(Clone, Debug, Default)]
pub struct JointTrack {
    pub joint: usize,
    pub translation: Option<Track<Vec3>>,
    pub rotation: Option<Track<Quat>>,
    pub scale: Option<Track<Vec3>>,
}

type Cursors = [TrackCursor; 3];

impl JointTrack {
    pub fn new(joint: usize) -> Self {
        Self {
            joint,
            ..Self::default()
        }
    }

    fn sample(&self, rest: Transform, t: f32, cursor: &mut Cursors) -> Transform {
        Transform {
            translation: self
                .translation
                .as_ref()
                .map_or(rest.translation, |v| v.at(t, &mut cursor[0])),
            rotation: self
                .rotation
                .as_ref()
                .map_or(rest.rotation, |v| v.at(t, &mut cursor[1])),
            scale: self
                .scale
                .as_ref()
                .map_or(rest.scale, |v| v.at(t, &mut cursor[2])),
        }
    }
}

/// Immutable sparse animation channels addressed by skeleton joint index.
#[derive(Clone, Debug)]
pub struct Clip {
    timeline: Timeline,
    tracks: Vec<JointTrack>,
}

impl Clip {
    /// A clip may have no tracks, for example a rest pose or event-only clip.
    pub fn new(seconds: f32, mut tracks: Vec<JointTrack>) -> Result<Self> {
        let timeline = Timeline::new(seconds)?;
        tracks.sort_unstable_by_key(|t| t.joint);
        for (index, track) in tracks.iter().enumerate() {
            if index > 0 && tracks[index - 1].joint == track.joint {
                return Err(AnimationError::DuplicateTrack(track.joint));
            }
            if track
                .translation
                .as_ref()
                .is_some_and(|v| v.end_time() > seconds)
                || track
                    .rotation
                    .as_ref()
                    .is_some_and(|v| v.end_time() > seconds)
                || track.scale.as_ref().is_some_and(|v| v.end_time() > seconds)
            {
                return Err(AnimationError::TrackTooLong(track.joint));
            }
        }
        Ok(Self { timeline, tracks })
    }

    pub fn with_markers(mut self, markers: Vec<Marker>) -> Result<Self> {
        self.timeline = self.timeline.with_markers(markers)?;
        Ok(self)
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    pub fn tracks(&self) -> &[JointTrack] {
        &self.tracks
    }

    pub fn validate(&self, skeleton: &Skeleton) -> Result<()> {
        if let Some(last) = self.tracks.last() {
            skeleton.joint(last.joint)?;
        }
        Ok(())
    }

    /// Sample clamped local time into an existing pose, including all unanimated joints.
    pub fn sample_into(
        &self,
        skeleton: &Skeleton,
        seconds: f32,
        out: &mut [Transform],
    ) -> Result<()> {
        time(seconds)?;
        self.validate(skeleton)?;
        skeleton.check_len(out.len())?;
        self.sample(skeleton, seconds, out, &mut []);
        Ok(())
    }

    fn sample(&self, skeleton: &Skeleton, t: f32, out: &mut [Transform], cursors: &mut [Cursors]) {
        for (dst, joint) in out.iter_mut().zip(skeleton.joints()) {
            *dst = joint.rest;
        }
        for (index, track) in self.tracks.iter().enumerate() {
            let mut scratch = Cursors::default();
            let cursor = cursors.get_mut(index).unwrap_or(&mut scratch);
            out[track.joint] = track.sample(out[track.joint], t, cursor);
        }
    }

    fn root_sampler<'a>(
        &'a self,
        skeleton: &Skeleton,
        root: usize,
    ) -> Result<impl Fn(f32) -> RootMotion + 'a> {
        self.validate(skeleton)?;
        let joint = skeleton.joint(root)?;
        if joint.parent.is_some() {
            return Err(AnimationError::NotRoot(root));
        }
        let rest = joint.rest;
        let track = self
            .tracks
            .binary_search_by_key(&root, |track| track.joint)
            .ok()
            .map(|i| &self.tracks[i]);
        Ok(move |t| {
            let pose = track.map_or(rest, |track| track.sample(rest, t, &mut Cursors::default()));
            RootMotion {
                translation: pose.translation,
                rotation: pose.rotation,
            }
        })
    }

    /// Actor-local delta, including turns across loop seams. Postmultiply the actor by this
    /// delta and call [Self::strip_root_motion] on the pose to avoid applying it twice.
    /// Scale stays in the sampled pose. The step must come from this clip's timeline.
    pub fn root_motion(
        &self,
        skeleton: &Skeleton,
        root: usize,
        step: Step<'_>,
    ) -> Result<RootMotion> {
        if !step.belongs_to(&self.timeline) {
            return Err(AnimationError::WrongTimeline);
        }
        let sample = self.root_sampler(skeleton, root)?;
        let start = sample(0.0);
        let relative = |t| {
            // Compute pose(t) * inverse(pose(0)) without rotating the offset twice.
            // Any cancellation error here would be compounded on every loop.
            let pose = sample(t);
            let rotation = if pose.rotation == start.rotation || pose.rotation == -start.rotation {
                Quat::IDENTITY
            } else {
                (pose.rotation * start.rotation.conjugate()).normalize()
            };
            RootMotion {
                translation: pose.translation - rotation * start.translation,
                rotation,
            }
        };
        let mut delta = relative(step.previous_time()).inverse();
        if step.mode() == Playback::Loop && step.cycles() != 0 {
            delta = delta.compose(relative(self.timeline.duration()).powi(step.cycles()));
        }
        delta = delta.compose(relative(step.time()));
        if !delta.translation.is_finite() || !delta.rotation.is_normalized() {
            return Err(AnimationError::InvalidValue);
        }
        Ok(delta)
    }

    /// Restore the chosen root's initial position and rotation, preserving its animated scale.
    pub fn strip_root_motion(
        &self,
        skeleton: &Skeleton,
        root: usize,
        pose: &mut [Transform],
    ) -> Result<()> {
        skeleton.check_len(pose.len())?;
        let start = self.root_sampler(skeleton, root)?(0.0);
        pose[root].translation = start.translation;
        pose[root].rotation = start.rotation;
        Ok(())
    }
}

/// A rigid transform, composed in the same order as model matrices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RootMotion {
    pub translation: Vec3,
    pub rotation: Quat,
}

impl RootMotion {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
    };

    pub fn matrix(self) -> Mat4 {
        Mat4::from_rotation_translation(self.rotation, self.translation)
    }

    pub fn compose(self, rhs: Self) -> Self {
        Self {
            translation: self.translation + self.rotation * rhs.translation,
            rotation: (self.rotation * rhs.rotation).normalize(),
        }
    }

    pub fn inverse(self) -> Self {
        let rotation = self.rotation.conjugate();
        Self {
            rotation,
            translation: rotation * -self.translation,
        }
    }

    // Exponentiation by squaring also handles reversed and very large traversals.
    fn powi(self, exponent: i32) -> Self {
        let mut base = if exponent < 0 { self.inverse() } else { self };
        let mut n = exponent.unsigned_abs();
        let mut result = Self::IDENTITY;
        while n != 0 {
            if n & 1 != 0 {
                result = result.compose(base);
            }
            n >>= 1;
            if n != 0 {
                base = base.compose(base);
            }
        }
        result
    }
}

#[derive(Clone, Debug)]
struct Channel<'a> {
    clip: &'a Clip,
    head: Playhead<'a>,
    cursors: Vec<Cursors>,
}

impl<'a> Channel<'a> {
    fn new(clip: &'a Clip, mode: Playback) -> Self {
        Self {
            clip,
            head: clip.timeline.play(mode),
            cursors: vec![Cursors::default(); clip.tracks.len()],
        }
    }

    fn sample(&mut self, skeleton: &Skeleton, out: &mut [Transform]) {
        self.clip
            .sample(skeleton, self.head.time(), out, &mut self.cursors);
    }
}

#[derive(Clone, Debug)]
struct Fade<'a> {
    source: Option<Channel<'a>>,
    elapsed: f64,
    duration: f32,
    ease: Ease,
}

/// One skeleton instance with cached track cursors and two reusable pose buffers.
/// A fade advances both clips. Interrupting it freezes the current blend as the new source.
#[derive(Clone, Debug)]
pub struct Animator<'a> {
    skeleton: &'a Skeleton,
    active: Channel<'a>,
    fade: Option<Fade<'a>>,
    pose: Vec<Transform>,
    source_pose: Vec<Transform>,
}

impl<'a> Animator<'a> {
    pub fn new(skeleton: &'a Skeleton, clip: &'a Clip, mode: Playback) -> Result<Self> {
        clip.validate(skeleton)?;
        let mut active = Channel::new(clip, mode);
        let mut pose = skeleton.rest_pose();
        active.sample(skeleton, &mut pose);
        Ok(Self {
            skeleton,
            active,
            fade: None,
            pose,
            source_pose: skeleton.rest_pose(),
        })
    }

    pub fn clip(&self) -> &'a Clip {
        self.active.clip
    }

    pub fn time(&self) -> f32 {
        self.active.head.time()
    }

    pub fn is_finished(&self) -> bool {
        self.active.head.is_finished() && !self.is_fading()
    }

    pub fn is_fading(&self) -> bool {
        self.fade.is_some()
    }

    pub fn pose(&self) -> &[Transform] {
        &self.pose
    }

    /// Apply layers or IK here after advancing. The next sample replaces these edits.
    pub fn pose_mut(&mut self) -> &mut [Transform] {
        &mut self.pose
    }

    /// Jump within the active clip and cancel any transition. No events are generated.
    pub fn seek(&mut self, seconds: f32) -> Result<()> {
        self.active.head.seek(seconds)?;
        self.fade = None;
        self.active.sample(self.skeleton, &mut self.pose);
        Ok(())
    }

    /// Start the destination at time zero. Zero seconds switches immediately.
    pub fn crossfade(
        &mut self,
        clip: &'a Clip,
        mode: Playback,
        seconds: f32,
        ease: Ease,
    ) -> Result<()> {
        clip.validate(self.skeleton)?;
        if seconds != 0.0 {
            duration(seconds)?;
        }
        let next = Channel::new(clip, mode);
        if seconds == 0.0 {
            self.active = next;
            return self.seek(0.0);
        }

        let source = if self.fade.is_some() {
            self.skeleton.check_pose(&self.pose)?;
            self.source_pose.copy_from_slice(&self.pose);
            self.active = next;
            None
        } else {
            Some(std::mem::replace(&mut self.active, next))
        };
        self.fade = Some(Fade {
            source,
            elapsed: 0.0,
            duration: seconds,
            ease,
        });
        Ok(())
    }

    /// Advance signed clip time. Fades use absolute elapsed time. Only the destination
    /// emits events and supplies a root-motion step while fading.
    pub fn advance(&mut self, delta: f32) -> Result<Step<'a>> {
        let mut head = self.active.head;
        let step = head.advance(delta)?;
        if let Some(fade) = &mut self.fade {
            let elapsed = fade.elapsed + delta.abs() as f64;
            if elapsed as f32 >= fade.duration {
                self.fade = None;
            } else {
                if let Some(source) = &mut fade.source {
                    source.head.advance(delta)?;
                    source.sample(self.skeleton, &mut self.source_pose);
                }
                fade.elapsed = elapsed;
            }
        }
        self.active.head = head;
        self.active.sample(self.skeleton, &mut self.pose);
        if let Some(fade) = &self.fade {
            let amount = fade
                .ease
                .apply((fade.elapsed / fade.duration as f64) as f32);
            for (dst, src) in self.pose.iter_mut().zip(&self.source_pose) {
                *dst = src.interpolate(*dst, amount);
            }
        }
        Ok(step)
    }
}
