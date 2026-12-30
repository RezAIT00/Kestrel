//! Native file lifecycle. Dropped bytes have no trusted source path. The
//! editor saves them as a new document, never over the previous scene.
use super::*;
use kestrel::project::{
    Reload,
    files::{self, FileResult},
    folder::{Dependencies, GameFolder},
};
use std::path::{Path, PathBuf};
pub struct SceneFile {
    path: std::path::PathBuf,
    pub data: String,
    stamp: Option<std::time::SystemTime>,
    dependencies: Option<Dependencies>,
    game: Option<GameFile>,
    multi: bool,
}
impl SceneFile {
    fn document(path: &std::path::Path) -> std::io::Result<String> {
        use std::io::{Error, ErrorKind, Read};
        let file = std::fs::File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(Error::new(ErrorKind::InvalidInput, "expected a file"));
        }
        let mut content = Vec::new();
        const LIMIT: u64 = 16 * 1024 * 1024;
        file.take(LIMIT + 1).read_to_end(&mut content)?;
        if content.len() as u64 > LIMIT {
            return Err(Error::new(ErrorKind::InvalidData, "scene exceeds 16 MiB"));
        }
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("kpak"))
        {
            let pack = kestrel_assets::Pack::from_vec(content)?;
            content = pack
                .get("main.kestrel.json")
                .ok_or_else(|| Error::new(ErrorKind::InvalidData, "no main.kestrel.json in pack"))?
                .to_owned();
        }
        let text = String::from_utf8(content).map_err(|e| Error::new(ErrorKind::InvalidData, e))?;
        Ok(text)
    }
    pub fn read(name: impl Into<std::path::PathBuf>) -> FileResult<Self> {
        let path = name.into();
        let stamp = path.metadata()?.modified().ok();
        if path.is_dir() {
            let folder = GameFolder::open(&path)?;
            return Ok(Self {
                path,
                stamp,
                data: String::new(),
                dependencies: Some(folder.dependencies),
                game: Some(folder.game),
                multi: true,
            });
        }
        let data = Self::document(&path)?;
        Ok(Self {
            path,
            data,
            stamp,
            dependencies: None,
            game: None,
            multi: false,
        })
    }

    pub fn load(&mut self, key: Option<&str>) -> FileResult<(Project, Option<Campaign>)> {
        if let Some(game) = self.game.take() {
            let (project, campaign) = game.select(key)?;
            return Ok((project, Some(campaign)));
        }
        let (project, campaign) = GameFile::load(self.text(), key)?;
        self.multi = campaign.is_some();
        Ok((project, campaign))
    }

    pub fn text(&self) -> &str {
        self.data.trim_start_matches('\u{feff}')
    }

    fn poll(&mut self) -> FileResult<Option<SceneFile>> {
        if let Some(deps) = &self.dependencies {
            return if deps.changed() {
                Self::read(&self.path).map(Some)
            } else {
                Ok(None)
            };
        }
        let stamp = self.path.metadata().and_then(|m| m.modified()).ok();
        if self.stamp == stamp {
            return Ok(None);
        }
        self.stamp = stamp;
        let next = Self::read(self.path.clone())?;
        Ok((next.data != self.data).then_some(next))
    }

    fn is_packed(&self) -> bool {
        self.multi
            || self
                .path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("kpak"))
    }
}

/// Progress is only written to an explicitly selected path. A checkpoint is
/// small and contains no embedded game resources or input history.
pub struct Profile {
    path: PathBuf,
    original: Option<String>,
}
impl Profile {
    pub fn open(
        path: PathBuf,
        project: &mut Project,
        campaign: Option<&mut Campaign>,
    ) -> FileResult<Self> {
        let campaign = campaign.ok_or("--profile requires a game folder or bundle")?;
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("json"))
        {
            return Err("choose a .json file for progress".into());
        }
        let original = if path.try_exists()? {
            let doc = files::read(&path)?;
            *project =
                campaign.restore(serde_json::from_str(doc.trim_start_matches('\u{feff}'))?)?;
            Some(doc)
        } else {
            None
        };
        let mut profile = Self { path, original };
        if profile.original.is_none() {
            profile.save(campaign)?;
        }
        Ok(profile)
    }
    pub fn save(&mut self, campaign: &Campaign) -> FileResult<()> {
        let data = serde_json::to_string_pretty(campaign.checkpoint())? + "\n";
        if self.original.as_ref() != Some(&data) {
            files::publish(&self.path, data.as_bytes(), self.original.as_deref())?;
            self.original = Some(data);
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Document {
    pub source: Option<SceneFile>,
    pub profile: Option<Profile>,
    pub save_as: Option<PathBuf>,
    pub watch: bool,
    pub saved_revision: u64,
    budget: f32,
    message: String,
    remaining: f32,
    confirm_close: Option<u64>,
}

impl Document {
    pub fn new(
        source: Option<SceneFile>,
        save_as: Option<PathBuf>,
        watch: bool,
        revision: u64,
    ) -> FileResult<Self> {
        if let Some(path) = &save_as {
            if !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("json"))
            {
                return Err("--save-as expects a new .json file".into());
            }
            if path.try_exists()? {
                return Err(format!("destination already exists: {}", path.display()).into());
            }
        }
        Ok(Self {
            source,
            save_as,
            watch,
            saved_revision: revision,
            ..Self::default()
        })
    }
    pub fn dirty(&self, project: &Project) -> bool {
        self.saved_revision != project.scene().revision()
    }
    pub fn status(&self) -> Option<&str> {
        (self.remaining > 0.).then_some(&self.message)
    }
    fn show(&mut self, message: impl Into<String>) {
        self.confirm_close = None;
        self.message = message.into();
        self.remaining = 4.;
        eprintln!("Kestrel: {}", self.message);
    }
    pub fn can_discard(&mut self, project: &Project) -> bool {
        let rev = project.scene().revision();
        if !self.dirty(project) || (self.remaining > 0. && self.confirm_close == Some(rev)) {
            return true;
        }
        self.show("Unsaved edits. Ctrl S saves. Close again to discard");
        self.confirm_close = Some(rev);
        false
    }
    fn suggested_path(project: &Project) -> PathBuf {
        let mut stem = project
            .scene()
            .name()
            .chars()
            .take(72)
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>();
        if stem.is_empty() {
            stem.push_str("Untitled");
        }
        PathBuf::from(format!("Kestrel-{stem}.kestrel.json"))
    }
    fn save(&mut self, project: &Project) -> FileResult<()> {
        let previous = self
            .source
            .as_ref()
            .filter(|s| !s.is_packed() && self.save_as.is_none());
        let path = self
            .save_as
            .clone()
            .or_else(|| previous.map(|s| s.path.clone()))
            .unwrap_or_else(|| Self::suggested_path(project));
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("json"))
        {
            return Err("saving requires a .json destination. Use --save-as FILE.json".into());
        }
        let data = files::snapshot(project)?;
        files::publish(&path, data.as_bytes(), previous.map(|s| s.data.as_str()))?;
        let stamp = path.metadata().and_then(|m| m.modified()).ok();
        self.show(format!("Saved {}", file_name(&path)));
        self.source = Some(SceneFile {
            path,
            data,
            stamp,
            dependencies: None,
            game: None,
            multi: false,
        });
        self.save_as = None;
        self.saved_revision = project.scene().revision();
        Ok(())
    }
    fn update(
        &mut self,
        project: &mut Project,
        campaign: &mut Option<Campaign>,
        dt: f32,
        dragging: bool,
    ) -> FileResult<Option<Reload>> {
        self.remaining -= dt;
        if !self.watch || dragging {
            return Ok(None);
        }
        self.budget += dt;
        if self.budget < 0.2 {
            return Ok(None);
        }
        self.budget = 0.;
        let Some(src) = self.source.as_mut() else {
            return Ok(None);
        };
        let Some(mut next) = src.poll()? else {
            return Ok(None);
        };
        if self.dirty(project) {
            return Err("external change detected. Local edits are still open. Use Ctrl+Shift+S to save a copy".into());
        }
        let (candidate, mut replacement) = next.load(campaign.as_ref().map(Campaign::key))?;
        if let (Some(old), Some(new)) = (campaign.as_ref(), replacement.as_mut()) {
            new.inherit(old);
        }
        let change = project.reload(candidate)?;
        *campaign = replacement;
        self.saved_revision = project.scene().revision();
        self.source = Some(next);
        self.show(match change {
            Reload::Unchanged => "Scene refreshed",
            Reload::Scripts => "Scripts reloaded. Kept play state",
            Reload::Restart => "Scene reloaded",
        });
        Ok(Some(change))
    }
    fn save_copy(&mut self, project: &Project) -> FileResult<()> {
        let folder = self
            .source
            .as_ref()
            .and_then(|s| s.path.parent())
            .unwrap_or(Path::new("."));
        let stem = Self::suggested_path(project);
        let stem = stem.file_name().unwrap().to_string_lossy();
        let stem = stem.trim_end_matches(".kestrel.json");
        let path = (1..=9999)
            .map(|n| folder.join(format!("{stem}-copy-{n}.kestrel.json")))
            .find(|candidate| !candidate.exists())
            .ok_or("no available copy name")?;
        let previous = self.save_as.replace(path);
        if let Err(err) = self.save(project) {
            self.save_as = previous;
            return Err(err);
        }
        Ok(())
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

impl App {
    pub fn desktop_sync(&mut self, dt: f32) {
        let dragging = self.drag.is_some() || self.sculpt.is_some() || self.brush.is_some();
        match self
            .document
            .update(&mut self.project, &mut self.campaign, dt, dragging)
        {
            Ok(Some(Reload::Restart)) => {
                let was_playing = self.mode == Mode::Play;
                self.reset_document(was_playing || !self.editor);
            }
            Ok(Some(Reload::Scripts)) => {
                self.notifications.clear();
                self.recorder = None;
                self.playback = None;
                self.state();
            }
            Err(e) => {
                // Back off while a source editor holds an incomplete file.
                self.document.budget = -1.8;
                self.notify(format!("Reload rejected. {e}"))
            }
            _ => {}
        }
    }
    pub fn desktop_save(&mut self, copy: bool) -> Result<(), String> {
        if self.drag.is_some() {
            return Err("Finish dragging before saving".into());
        }
        let result = if copy {
            self.document.save_copy(&self.project)
        } else {
            self.document.save(&self.project)
        };
        result.map_err(|e| format!("Save failed. {e}"))?;
        self.campaign = None;
        self.campaign_auto = false;
        self.document.profile = None;
        self.notifications.clear();
        Ok(())
    }
    pub fn desktop_drop_scene(&mut self, json: &str) -> Result<(), String> {
        if self.editor && self.document.dirty(&self.project) {
            return Err("Save local edits before opening another scene".into());
        }
        let (p, campaign) = GameFile::load(json, None).map_err(|e| e.to_string())?;
        self.document = Document {
            saved_revision: p.scene().revision(),
            ..Document::default()
        };
        self.campaign = campaign;
        self.project = p;
        self.reset_document(!self.editor);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kestrel::project::{Edit, Patch};
    use std::fs;

    const BODY: &str = r#"{"name":"Ticket","version":1,"nodes":[{"id":7,"name":"Before"}]}"#;

    struct Sandbox(PathBuf);
    impl Sandbox {
        fn new(label: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("Kestrel edit {} {label}", std::process::id()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for Sandbox {
        fn drop(&mut self) {
            // Only remove the unique directory created by Sandbox::new.
            assert_eq!(self.0.parent().unwrap(), std::env::temp_dir());
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn rename(p: &mut Project, name: &str) {
        let change = Edit::Rename {
            id: 7,
            name: name.to_owned(),
        };
        p.apply(&Patch {
            base_revision: p.scene().revision(),
            ops: vec![change],
        })
        .unwrap();
    }

    #[test]
    fn file_conflict_never_erases_local_edits_or_external_work() {
        let tmp = Sandbox::new("conflict");
        let path = tmp.0.join("source.json");
        fs::write(&path, format!("\u{feff}{BODY}")).unwrap();
        let source = SceneFile::read(&path).unwrap();
        let mut p = Project::from_json(source.text()).unwrap();
        let mut doc = Document::new(Some(source), None, true, 0).unwrap();
        rename(&mut p, "On disk");
        doc.save(&p).unwrap();
        assert!(!doc.dirty(&p));
        assert!(doc.update(&mut p, &mut None, 1., false).unwrap().is_none());
        rename(&mut p, "Local");
        assert!(!doc.can_discard(&p));
        assert!(doc.can_discard(&p));
        rename(&mut p, "Local again");
        assert!(!doc.can_discard(&p));
        fs::write(&path, BODY).unwrap();
        doc.source.as_mut().unwrap().stamp = None;
        assert!(doc.update(&mut p, &mut None, 1., false).is_err());
        assert!(doc.save(&p).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), BODY);
        assert_eq!(p.scene().node(7).unwrap().name, "Local again");
        doc.save_copy(&p).unwrap();
        assert!(doc.can_discard(&p));
        let copy = &doc.source.as_ref().unwrap().path;
        assert_ne!(copy, &path);
        assert!(fs::read_to_string(copy).unwrap().contains("Local again"));
        assert_eq!(fs::read_to_string(path).unwrap(), BODY);
    }

    #[test]
    fn fresh_destination_and_failed_watch_keep_the_last_good_scene() {
        let tmp = Sandbox::new("new");
        let path = tmp.0.join("new scene.json");
        let mut p = Project::from_json(BODY).unwrap();
        let mut doc = Document::new(None, Some(path.clone()), true, 0).unwrap();
        assert!(!path.exists());
        doc.save(&p).unwrap();
        assert!(Document::new(None, Some(path.clone()), false, 0).is_err());
        fs::write(&path, "{").unwrap();
        doc.source.as_mut().unwrap().stamp = None;
        assert!(doc.update(&mut p, &mut None, 1., false).is_err());
        assert_eq!(p.scene().node(7).unwrap().name, "Before");
        fs::write(&path, BODY.replace("Before", "After")).unwrap();
        doc.source.as_mut().unwrap().stamp = None;
        assert!(doc.update(&mut p, &mut None, 1., true).unwrap().is_none());
        assert_eq!(
            doc.update(&mut p, &mut None, 1., false).unwrap(),
            Some(Reload::Restart)
        );
        assert_eq!(p.scene().node(7).unwrap().name, "After");
        assert!(!doc.dirty(&p));
    }

    fn journey() -> GameFile {
        GameFile::new(
            "Journey".into(),
            ["starwake", "beacon"]
                .into_iter()
                .map(|key| {
                    let text = SAMPLES.iter().find(|p| p.0 == key).unwrap().1;
                    (key.into(), serde_json::from_str(text).unwrap())
                })
                .collect(),
        )
        .unwrap()
    }

    #[test]
    fn watch_the_selected_level_and_recover_from_invalid_edits() {
        let tmp = Sandbox::new("watched game");
        let root = tmp.0.join("Game");
        GameFolder::create(&root, &journey()).unwrap();
        let mut source = SceneFile::read(&root).unwrap();
        let (mut p, mut campaign) = source.load(Some("beacon")).unwrap();
        let mut doc = Document::new(Some(source), None, true, p.scene().revision()).unwrap();
        p.simulation.step(Controls::default()).unwrap();
        let script = root.join("scripts/02-beacon-8.rs");
        let original = fs::read_to_string(&script).unwrap();
        fs::write(&script, "bad syntax").unwrap();
        assert!(doc.update(&mut p, &mut campaign, 1., false).is_err());
        assert_eq!(p.simulation.tick, 1);
        assert_eq!(campaign.as_ref().unwrap().key(), "beacon");
        fs::write(&script, original.replace("0.06", "0.039")).unwrap();
        assert!(doc.update(&mut p, &mut campaign, 1., false).is_err());
        let replacement = kestrel::project::Script::preset("spin").unwrap();
        fs::write(&script, replacement.source).unwrap();
        fs::write(
            script.with_extension("wasm"),
            include_bytes!("../../script/presets/spin.wasm"),
        )
        .unwrap();
        assert_eq!(
            doc.update(&mut p, &mut campaign, 1., false).unwrap(),
            Some(Reload::Scripts)
        );
        assert_eq!(p.simulation.tick, 1);
        assert!(
            doc.update(&mut p, &mut campaign, 1., false)
                .unwrap()
                .is_none()
        );
        let manifest = root.join("game.json");
        let mut data: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&manifest).unwrap()).unwrap();
        data["levels"].as_array_mut().unwrap().swap(0, 1);
        fs::write(&manifest, data.to_string()).unwrap();
        assert_eq!(
            doc.update(&mut p, &mut campaign, 1., false).unwrap(),
            Some(Reload::Unchanged)
        );
        assert_eq!(campaign.as_ref().unwrap().index(), 0);
        assert_eq!(p.simulation.tick, 1);
    }

    #[test]
    fn profile_is_guarded_and_saving_a_level_never_replaces_a_bundle() {
        let tmp = Sandbox::new("profile");
        let bundle = tmp.0.join("whole-game.json");
        let original = journey().to_json().unwrap();
        fs::write(&bundle, &original).unwrap();
        let mut source = SceneFile::read(&bundle).unwrap();
        let (mut p, mut campaign) = source.load(None).unwrap();
        assert!(source.is_packed());
        let mut doc = Document::new(Some(source), None, false, p.scene().revision()).unwrap();
        doc.save_copy(&p).unwrap();
        assert_eq!(fs::read_to_string(&bundle).unwrap(), original);
        let profile = tmp.0.join("Progress.json");
        let mut writer = Profile::open(profile.clone(), &mut p, campaign.as_mut()).unwrap();
        p.simulation.autoplay(900).unwrap();
        let c = campaign.as_mut().unwrap();
        c.advance(&p.simulation).unwrap();
        writer.save(c).unwrap();
        let (mut p, mut next) = journey().select(None).unwrap();
        Profile::open(profile.clone(), &mut p, Some(&mut next)).unwrap();
        assert_eq!(next.key(), "beacon");
        assert_eq!(p.scene().name(), "Beacon Bay");
        assert_eq!(next.checkpoint(), c.checkpoint());
        fs::write(&profile, "external edits").unwrap();
        c.restart().unwrap();
        assert!(writer.save(c).is_err());
        assert_eq!(fs::read_to_string(&profile).unwrap(), "external edits");
        assert!(Profile::open(profile, &mut p, Some(&mut next)).is_err());
        assert_eq!(next.key(), "beacon");
    }
}
