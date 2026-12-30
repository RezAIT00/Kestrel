//! Only the path chosen on the command line is writable by an MCP client.
use super::{AnyResult, Project, Value};
pub use kestrel_project::files::{create, read, snapshot};
use kestrel_project::{Campaign, GameFile, files::publish};
use std::path::{Path, PathBuf};

pub struct Session {
    pub project: Project,
    pub campaign: Option<Campaign>,
    file: Option<(PathBuf, String)>,
}

impl Session {
    pub fn open(input: &str, write: bool) -> AnyResult<Self> {
        if let Some((_, data)) = kestrel_project::SAMPLES
            .iter()
            .find(|(key, _)| *key == input)
        {
            if write {
                return Err(
                    "a built-in sample cannot be overwritten. Choose a scene JSON file".into(),
                );
            }
            return Ok(Self {
                project: Project::from_json(data)?,
                campaign: None,
                file: None,
            });
        }
        let path = Path::new(input)
            .canonicalize()
            .map_err(|e| format!("cannot resolve {input}: {e}"))?;
        #[cfg(not(target_arch = "wasm32"))]
        if path.is_dir() {
            if write {
                return Err(
                    "cannot overwrite a game folder with a scene. Use a new scene output".into(),
                );
            }
            let (project, campaign) = kestrel_project::folder::GameFolder::open(&path)?
                .game
                .select(None)?;
            return Ok(Self {
                project,
                campaign: Some(campaign),
                file: None,
            });
        }
        let source = read(&path)?;
        let (project, campaign) = GameFile::load(&source, None)?;
        if write && campaign.is_some() {
            return Err("cannot overwrite a game with a scene. Use a new scene output".into());
        }
        Ok(Self {
            project,
            campaign,
            file: write.then_some((path, source)),
        })
    }
    pub fn document(input: &str) -> AnyResult<(String, String)> {
        let session = Self::open(input, false)?;
        if let Some(campaign) = session.campaign {
            let game = campaign.game();
            Ok((game.title().to_owned(), game.to_json()?))
        } else {
            let scene = session.project.scene();
            Ok((scene.name().to_owned(), scene.to_snapshot_json()?))
        }
    }
    pub fn persistent(&self) -> bool {
        self.file.is_some()
    }
    pub fn invoke(&mut self, name: &str, args: &Value) -> AnyResult<Value> {
        // Preserve the live document and both history stacks on disk failure.
        if let Some((path, original)) = &mut self.file
            && matches!(name, "apply" | "undo" | "redo")
        {
            let mut staged = Project::new(self.project.scene().clone())?;
            let result = staged.invoke(name, args)?;
            let updated = snapshot(&staged)?;
            publish(path, updated.as_bytes(), Some(original))?;
            *original = updated;
            self.project = staged;
            Ok(result)
        } else {
            Ok(self.project.invoke(name, args)?)
        }
    }
}
