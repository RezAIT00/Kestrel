//! Scrubbing samples animation tracks without running gameplay or scripts.
//! Recording replaces one component in a standard, undoable scene edit.
use super::*;
use kestrel::project::{Animation, Edit, PoseKey};
use serde_json::{Value, json};

impl App {
    pub fn seek(&mut self, frame: Option<u32>) -> Result<(), String> {
        if self.mode != Mode::Edit {
            return Err("Stop play mode before scrubbing".into());
        }
        if frame.is_some_and(|v| v > 36_000) {
            return Err("Frame exceeds the clip limit".into());
        }
        self.drag = None;
        self.cursor = frame;
        self.project.simulation.seek_animation(frame);
        self.pose_message();
        Ok(())
    }
    pub fn pose_message(&self) {
        if !self.editor {
            return;
        }
        let Some(frame) = self.cursor else { return };
        let Some(o) = self
            .selection
            .and_then(|id| self.project.simulation.object(id))
        else {
            return;
        };
        bridge::send(json!({"type":"pose","id":o.id,"frame":frame,
            "translation":o.position,"rotation":o.rotation,"scale":o.scale}));
    }
    pub fn record(&mut self, id: u32, edit: Option<Edit>) -> Result<(), String> {
        let frame = self.cursor.ok_or("Open the animation timeline first")?;
        if self.mode != Mode::Edit || self.selection != Some(id) {
            return Err("Select this node in edit mode to record a key".into());
        }
        let n = self.project.scene().node(id).ok_or("missing node")?;
        let pose = self.project.simulation.object(id).ok_or("missing pose")?;
        let mut value = PoseKey::new(frame, pose.position, pose.rotation, pose.scale);
        if let Some(edit) = edit {
            let Edit::SetTransform {
                id: target,
                translation,
                rotation,
                scale,
            } = edit
            else {
                return Err("expected a transform key".into());
            };
            if target != id {
                return Err("key target mismatch".into());
            }
            value.translation = translation.or(value.translation);
            value.rotation = rotation.or(value.rotation);
            value.scale = scale.or(value.scale);
        }
        let mut clip: Animation = n
            .components
            .get("animation")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        if clip.keys.is_empty() && frame > 0 {
            clip.record(PoseKey::new(0, n.translation, n.rotation, n.scale));
        }
        clip.record(value);
        self.change(
            vec![Edit::SetComponent {
                id,
                key: "animation".into(),
                value: json!(clip),
            }],
            Some(id),
        )
    }
    pub fn timeline_command(&mut self, v: &Value) -> Result<(), String> {
        match v["type"].as_str() {
            Some("seek") => {
                self.seek(serde_json::from_value(v["frame"].clone()).map_err(|e| e.to_string())?)
            }
            Some("keyframe") => {
                let id = serde_json::from_value(v["id"].clone()).map_err(|e| e.to_string())?;
                let edit = serde_json::from_value(v["edit"].clone()).map_err(|e| e.to_string())?;
                self.record(id, edit)
            }
            _ => Err("unknown timeline command".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_record_and_undo_do_not_run_simulation() {
        let mut app = App::new(Project::from_json(SAMPLES[0].1).unwrap(), true);
        app.select(Some(5));
        app.seek(Some(30)).unwrap();
        assert!(app.record(5, None).is_err()); // Static blocker
        assert_eq!(app.project.scene().revision(), 0);
        app.select(Some(17));
        app.seek(Some(60)).unwrap();
        let original = app.project.simulation.object(17).unwrap().position;
        let next = original + Vec3::Y;
        app.command(json!({"type":"keyframe","id":17,"edit":{"op":"set_transform","id":17,"translation":next}})).unwrap();
        app.seek(Some(30)).unwrap();
        assert!(
            (app.project.simulation.object(17).unwrap().position.y - original.y - 0.5).abs()
                < 0.00001
        );
        assert_eq!(app.project.simulation.tick, 0);
        app.command(json!({"type":"undo"})).unwrap();
        assert_eq!(
            app.project.simulation.object(17).unwrap().position,
            original
        );
        app.command(json!({"type":"redo"})).unwrap();
        app.mode("play").unwrap();
        assert_eq!(app.cursor, None);
        assert_eq!(
            app.project.simulation.object(17).unwrap().position,
            original
        );
    }
}
