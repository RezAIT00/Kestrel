use super::*;
use glam::{EulerRot, Quat, Vec2, Vec3};
use kestrel_physics2d as p2;
use kestrel_physics3d as p3;

/// Counters for the current 2D or 3D physics world. Contacts count witnesses,
/// so a pair of faces may contribute more than one contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PhysicsStats {
    pub bodies: usize,
    pub contacts: usize,
    pub sleeping: usize,
}

#[derive(Clone, Copy)]
pub(crate) enum Link {
    Two(p2::BodyId),
    Three(p3::BodyId),
}

pub(crate) struct Physics {
    pub(crate) two: p2::World,
    pub(crate) three: p3::World,
    use_2d: bool,
    count: usize,
}

impl Physics {
    pub fn stats(&self) -> PhysicsStats {
        if self.use_2d {
            PhysicsStats {
                bodies: self.two.bodies().len(),
                contacts: self.two.contacts().len(),
                sleeping: 0,
            }
        } else {
            PhysicsStats {
                bodies: self.three.bodies().len(),
                contacts: self.three.contacts().len(),
                sleeping: self.three.sleeping_count(),
            }
        }
    }
    pub fn new(env: Environment) -> Self {
        let mut three = p3::World::new();
        three.gravity.y = -env.gravity;
        three
            .set_sleeping(Some(p3::SleepSettings::default()))
            .expect("valid default thresholds");
        let two = p2::World::new(Vec2::Y * env.gravity);
        Self {
            two,
            three,
            use_2d: env.is_2d(),
            count: 0,
        }
    }

    pub fn insert(&mut self, n: &Node, b: RigidBody) -> Result<Link> {
        self.count += 1;
        require(
            self.count <= 512,
            "project physics supports up to 512 bodies",
        )?;
        require(n.parent.is_none(), "rigid bodies must be root nodes")?;
        require(
            (0.0001..=1e5).contains(&b.mass)
                && (0.0..=1.).contains(&b.restitution)
                && (0.0..=100.).contains(&b.friction)
                && b.velocity.abs().max_element() <= 1e4
                && b.angular_velocity.abs().max_element() <= 1e4
                && b.gravity_scale.abs() <= 1e3,
            "invalid body material, mass or velocity",
        )?;
        let s = n.scale.abs();
        if self.use_2d {
            require(
                n.rotation.x.abs() + n.rotation.y.abs() < 0.0001,
                "2D bodies can only rotate around Z",
            )?;
            let shape = match b.shape {
                Collider::Sphere => p2::Shape::circle(s.x.max(s.y) * 0.5),
                Collider::Box => p2::Shape::rectangle(s.x, s.y),
                _ => return Err(Error("2D bodies support box and sphere".into())),
            };
            let p = n.translation.truncate();
            let mut body = match b.kind {
                BodyType::Fixed => p2::Body::fixed(shape, p),
                BodyType::Kinematic => p2::Body::kinematic(shape, p),
                BodyType::Dynamic => p2::Body::dynamic(shape, p),
            };
            body.angle = n.rotation.to_euler(EulerRot::ZYX).0;
            body.mass = b.mass;
            body.sensor = b.sensor;
            body.friction = b.friction;
            body.gravity_scale = b.gravity_scale;
            body.restitution = b.restitution;
            body.velocity = b.velocity.truncate();
            body.angular_velocity = b.angular_velocity.z;
            body.user_data = n.id.into();
            body.continuous =
                b.kind == BodyType::Dynamic && b.shape == Collider::Sphere && !b.sensor;
            self.two
                .insert(body)
                .map(Link::Two)
                .map_err(|e| Error(e.to_string()))
        } else {
            let shape = match b.shape {
                Collider::Sphere => p3::Shape::sphere(s.max_element() * 0.5),
                Collider::Plane => p3::Shape::plane(Vec3::Y),
                Collider::Box => p3::Shape::cuboid(s * 0.5),
                Collider::Capsule => p3::Shape::capsule(s.y * 0.25, s.x.max(s.z) * 0.5),
            };
            let p = n.translation;
            let mut body = match b.kind {
                BodyType::Fixed => p3::Body::fixed(shape, p),
                BodyType::Kinematic => p3::Body::kinematic(shape, p),
                BodyType::Dynamic => p3::Body::dynamic(shape, p, b.mass),
            };
            body.rotation = n.rotation;
            body.linear_velocity = b.velocity;
            body.angular_velocity = b.angular_velocity;
            body.friction = b.friction;
            body.restitution = b.restitution;
            body.is_sensor = b.sensor;
            body.continuous =
                b.kind == BodyType::Dynamic && b.shape == Collider::Sphere && !b.sensor;
            body.gravity_scale = b.gravity_scale;
            self.three
                .add_body(body)
                .map(Link::Three)
                .map_err(|e| Error(e.to_string()))
        }
    }
    pub fn add_tiles(&mut self, board: &Board) -> Result<()> {
        if self.count == 0 {
            return Ok(());
        }
        for (i, r) in board.rectangles().enumerate() {
            require(i < 2048, "map exceeds 2048 merged physics colliders")?;
            let size = r.max - r.min;
            let mut body =
                p2::Body::fixed(p2::Shape::rectangle(size.x, size.y), (r.min + r.max) * 0.5);
            body.user_data = board.id.into();
            self.two.insert(body).map_err(|e| Error(e.to_string()))?;
        }
        Ok(())
    }
    pub fn hide(&mut self, key: Link) {
        match key {
            Link::Two(id) => {
                self.two.remove(id);
            }
            Link::Three(id) => {
                self.three.remove_body(id);
            }
        }
    }
    pub fn step(&mut self) -> Result<()> {
        if self.count == 0 {
            return Ok(());
        }
        if self.use_2d {
            self.two.step().map_err(|e| Error(e.to_string()))?;
        } else {
            self.three
                .step(super::simulation::DT)
                .map_err(|e| Error(e.to_string()))?;
        }
        Ok(())
    }
    pub fn sync(&self, id: Link, position: &mut Vec3, rotation: &mut Quat) {
        match id {
            Link::Two(key) => {
                let b = self.two.body(key).unwrap();
                *position = b.position.extend(position.z);
                *rotation = Quat::from_rotation_z(b.angle);
            }
            Link::Three(key) => {
                let b = self.three.body(key).unwrap();
                *position = b.position;
                *rotation = b.rotation;
            }
        }
    }
    pub fn impulse(&mut self, id: Link, delta: Vec3) -> Result<()> {
        require(
            delta.is_finite() && delta.abs().max_element() <= 10_000.,
            "invalid impulse",
        )?;
        match id {
            Link::Two(key) => {
                let b = self.two.body_mut(key).unwrap();
                require(
                    b.kind == p2::BodyKind::Dynamic,
                    "impulses require a dynamic body",
                )?;
                b.velocity += delta.truncate() / b.mass;
            }
            Link::Three(key) => {
                let b = self.three.body_mut(key).unwrap();
                require(
                    b.kind == p3::BodyKind::Dynamic,
                    "impulses require a dynamic body",
                )?;
                b.linear_velocity += delta / b.mass;
            }
        }
        Ok(())
    }
}
