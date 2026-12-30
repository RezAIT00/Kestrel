use super::{Layout, Recipe, Theme};
use crate::{Project, Result};
use glam::{Vec2, Vec3, vec2, vec3};
use kestrel_ecs::Rng;
use serde_json::{Value, json};

#[derive(Default)]
struct Builder(Vec<Value>);
impl Builder {
    fn node(&mut self, name: &str, parent: u32, pos: Vec3, scale: Vec3, components: Value) -> u32 {
        let id = self.0.len() as u32 + 1;
        let mut n = json!({"id":id,"name":name,"components":components});
        if parent != 0 {
            n["parent"] = parent.into();
        }
        if pos != Vec3::ZERO {
            n["translation"] = json!(pos);
        }
        if scale != Vec3::ONE {
            n["scale"] = json!(scale);
        }
        self.0.push(n);
        id
    }
    fn group(&mut self, name: &str) -> u32 {
        self.node(name, 0, Vec3::ZERO, Vec3::ONE, json!({}))
    }
}

pub(super) fn build(spec: Recipe, map: &Layout, rng: &mut Rng, variant: usize) -> Result<Project> {
    let mut builder = Builder::default();
    let flat = spec.theme.flat();
    let half = map.half();
    let area = half * 2.;
    let warm = matches!(spec.theme, Theme::Forge | Theme::Oasis);
    let position = |at: Vec2, y: f32| {
        let pt = at - half;
        if flat {
            pt.extend(0.)
        } else {
            vec3(pt.x, y, pt.y)
        }
    };
    let world = if flat {
        json!({"mode":"2d","sky":if warm{"#211732"}else{"#173342"},"horizon":if warm{"#411f35"}else{"#0c2334"},
            "width":area.x+1.4,"portrait_width":10.5,"span":area.y+2.,"vignette":0.24,
            "bloom":if warm{0.46}else{0.12},"threshold":0.78})
    } else {
        let (sky, horizon, ambient, sun) = if warm {
            ("#ef956b", "#ffda9d", "#9e87ac", "#ffecd2")
        } else {
            ("#659fd0", "#d3ecfa", "#93a2b6", "#fff0d8")
        };
        json!({"mode":"3d","sky":sky,"horizon":horizon,"ambient":ambient,"sun":sun,
            "sun_direction":[0.45,-1.,-0.5],"strength":3.4,"yaw":0,"pitch":62,"shadows":true,
            "distance":(area.x*1.37).max(area.y*1.78),"fog":0.002,"bloom":0.18,"threshold":0.82,"vignette":0.13})
    };
    let lives = if spec.enemies == 0 { 0 } else { 3 };
    builder.node("Level",0,Vec3::ZERO,Vec3::ONE,json!({"world":world,"objective":{
        "win":"VAULT CLEARED","lose":"TRY AGAIN","limit_ticks":u32::from(spec.seconds)*60,"max_hits":lives
    }}));
    if spec.enemies != 0 || spec.seconds != 0 {
        let text = match (spec.enemies != 0, spec.seconds != 0) {
            (true, true) => "{remaining} S  + {lives}",
            (true, false) => "LIVES {lives}",
            _ => "TIME {remaining}",
        };
        builder.node(
            "Run status",
            0,
            Vec3::ZERO,
            Vec3::ONE,
            json!({"label":{"text":text,"anchor":"top_right","size":1.75}}),
        );
    }
    if flat {
        builder.node(
            "Maze tiles",
            0,
            (-half).extend(0.),
            Vec3::ONE,
            json!({"tiles":{"rows":map.tiles,"tile_size":1}}),
        );
    } else {
        build_ruins(&mut builder, map, warm, rng);
    }
    let avatar = if flat {
        if warm {
            json!({"sprite":{"shape":"rover","color":"#ffd25c","layer":8}})
        } else {
            json!({"sprite":{"shape":"scout","layer":8,"color":"#ff903c"}})
        }
    } else {
        json!({"mesh":{"shape":"pilot"}})
    };
    let mut actor = avatar;
    actor["player"] = json!({"radius":0.26,"speed":5.4,"face_direction":!flat||warm,
        "bounds":[1.1-half.x,1.1-half.y,half.x-1.1,half.y-1.1]});
    let player = builder.node(
        "Explorer",
        0,
        position(map.start, 0.03),
        Vec3::splat(if flat { 1.26 } else { 1.1 }),
        actor,
    );
    if !flat {
        builder.node(
            "Headlamp",
            player,
            vec3(0., 1.3, 0.),
            Vec3::ONE,
            json!({"light":{"range":3.,"intensity":3.5,"color":"#ffcc68"}}),
        );
    }
    let loot = builder.group("Treasures");
    for (i, &point) in map.goals.iter().enumerate() {
        let mut c = if flat {
            json!({"sprite":{"shape":"star","color":if warm{"#67ffe3"}else{"#ffce4b"},"layer":4}})
        } else {
            json!({"mesh":{"shape":"crystal","color":if warm{"#19cfde"}else{"#ff9e18"},"glow":0.36,"roughness":0.24,"metallic":0.23}})
        };
        c["motion"] =
            json!({"bob":0.11,"rate":2.2,"phase":i,"spin":if flat{[0.,0.,0.48]}else{[0.,1.8,0.]}});
        c["pickup"] = json!({"value":10,"radius":0.49});
        builder.node(
            &format!("Prize {:02}", i + 1),
            loot,
            position(point, 0.88),
            Vec3::splat(if flat { 1.15 } else { 0.88 }),
            c,
        );
    }
    if !map.enemies.is_empty() {
        let enemies = builder.group("Patrols");
        for (i, &point) in map.enemies.iter().enumerate() {
            let mut c = if flat {
                json!({"sprite":{"shape":"sentry","color":"#ff4465","layer":6}})
            } else {
                json!({"mesh":{"shape":"drone","color":"#ff6776","glow":0.25}})
            };
            let mut behavior = crate::Script::preset("patrol")?;
            let axis = if i % 2 == 0 {
                0
            } else if flat {
                1
            } else {
                2
            };
            behavior.params = [2., i as f32, 0., 0., 0., 0., 0., 0.];
            behavior.params[2 + axis] = 0.57;
            c["script"] = json!(behavior);
            c["hazard"] = json!({"radius":0.48,"penalty":3});
            builder.node(
                &format!("Patrol {:02}", i + 1),
                enemies,
                position(point, 0.88),
                Vec3::splat(1.14),
                c,
            );
        }
    }
    let name = format!("{} {}-{}", spec.theme.title(), spec.seed, variant + 1);
    Project::from_json(&json!({"name":name,"version":1,"nodes":builder.0}).to_string())
}

fn build_ruins(b: &mut Builder, map: &Layout, warm: bool, rng: &mut Rng) {
    let (floor, rock, cap, water, accent) = if warm {
        ("#efbc7f", "#a05a43", "#ffd38a", "#2e9caa", "#d58954")
    } else {
        ("#8ab76b", "#6e8382", "#cdd6bd", "#419ac0", "#859c8f")
    };
    let half = map.half();
    let area = 2. * half;
    let base = b.group("Terrace");
    b.node(
        "Lake",
        base,
        vec3(0., -0.92, 0.),
        vec3(140., 1., 140.),
        json!({"mesh":{"shape":"plane","color":water,"roughness":0.48,"cast":false}}),
    );
    b.node(
        "Foundation",
        base,
        vec3(0., -0.63, 0.),
        vec3(area.x + 0.2, 1.1, area.y + 0.2),
        json!({"mesh":{"shape":"cube","color":rock}}),
    );
    b.node(
        "Courtyard",
        base,
        vec3(0., -0.074, 0.),
        vec3(area.x, 0.148, area.y),
        json!({"mesh":{"shape":"cube","color":floor,"cast":false}}),
    );
    let walls = b.group("Walls");
    for (i, (p, d)) in map.walls().into_iter().enumerate() {
        let wall_color = if i % 5 == 0 { accent } else { rock };
        let height = rng.range(0.49, 0.68);
        b.node(
            &format!("Wall {}", i + 1),
            walls,
            vec3(p.x, height * 0.5, p.y),
            vec3(d.x, height, d.y),
            json!({"mesh":{"shape":"cube","color":wall_color},"blocker":{"half_extents":d*0.5}}),
        );
        b.node(
            "Coping",
            walls,
            vec3(p.x, height + 0.074, p.y),
            vec3(d.x + 0.024, 0.148, d.y + 0.024),
            json!({"mesh":{"shape":"cube","color":cap}}),
        );
    }
    let decor = b.group("Pillars and foliage");
    for row in (0..map.height).step_by(3) {
        for col in (0..map.width).step_by(3) {
            let p = vec2(col as f32 + 0.5, row as f32 + 0.5) - half;
            let edge = col == 0 || row == 0 || col + 1 == map.width || row + 1 == map.height;
            let h = if edge { 1.02 } else { 0.84 };
            b.node(
                "Pier",
                decor,
                vec3(p.x, h * 0.5, p.y),
                vec3(1.04, h, 1.04),
                json!({"mesh":{"shape":"cube","color":rock}}),
            );
            b.node(
                "Capital",
                decor,
                vec3(p.x, h + 0.084, p.y),
                vec3(1.13, 0.168, 1.13),
                json!({"mesh":{"shape":"cube","color":cap}}),
            );
            if rng.unit() < if edge { 0.68 } else { 0.43 } {
                let shape = if !warm && edge {
                    "pine"
                } else if warm && edge {
                    "rock"
                } else {
                    "flower"
                };
                let scale = if shape == "pine" {
                    rng.range(0.49, 0.81)
                } else {
                    rng.range(0.55, 1.04)
                };
                b.node(
                    "Garden",
                    decor,
                    vec3(p.x, h + 0.16, p.y),
                    Vec3::splat(scale),
                    json!({"mesh":{"shape":shape}}),
                );
            }
        }
    }
}
