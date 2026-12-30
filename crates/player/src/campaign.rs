//! Chapter changes share the same resource cleanup as opening a new scene.
use super::*;
use kestrel::project::Checkpoint;
use serde_json::json;

impl App {
    pub fn load_game(
        &mut self,
        game: GameFile,
        key: Option<&str>,
        play: bool,
    ) -> Result<(), String> {
        let (p, c) = game.select(key).map_err(|e| e.to_string())?;
        self.project = p;
        self.campaign = Some(c);
        self.reset_document(play);
        self.emit_level();
        Ok(())
    }

    fn emit_level(&self) {
        if let Some(c) = &self.campaign {
            bridge::send(
                json!({"type":"level","campaign":c.status(),"name":self.project.scene().name()}),
            );
        }
    }

    fn enter_level(&mut self, p: Project) {
        self.project = p;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.document.saved_revision = self.project.scene().revision();
        }
        self.reset_document(true);
        self.emit_level();
        self.save_progress();
    }

    pub fn save_progress(&mut self) {
        let Some(c) = &self.campaign else {
            return;
        };
        bridge::send(json!({"type":"progress","checkpoint":c.checkpoint(),"campaign":c.status()}));
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(profile) = &mut self.document.profile
            && let Err(error) = profile.save(c)
        {
            self.notify(format!("Could not save progress. {error}"));
        }
    }

    pub fn restore_progress(&mut self, data: Checkpoint) -> Result<(), String> {
        self.can_change_level()?;
        let campaign = self.campaign.as_mut().ok_or("No game is open")?;
        let p = campaign.restore(data).map_err(|e| e.to_string())?;
        self.enter_level(p);
        Ok(())
    }

    fn can_change_level(&self) -> Result<(), String> {
        if self.playback.is_some() || self.recorder.is_some() {
            return Err("Finish the replay or recording before switching levels".into());
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.editor && self.document.dirty(&self.project) {
            return Err("Save or discard edits before switching levels".into());
        }
        Ok(())
    }

    pub fn change_level(&mut self, restart: bool) -> Result<(), String> {
        self.can_change_level()?;
        let campaign = self.campaign.as_mut().ok_or("No game is open")?;
        let p = if restart {
            campaign.restart()
        } else {
            campaign.advance(&self.project.simulation)
        }
        .map_err(|e| e.to_string())?;
        self.enter_level(p);
        Ok(())
    }

    pub fn next_or_restart(&mut self) -> Result<(), String> {
        self.change_level(self.campaign.as_ref().is_some_and(|c| !c.has_next()))
    }

    /// When explicitly requested, autoplay crosses chapter boundaries. Normal
    /// route planning remains a one-level action.
    pub fn start_autoplay(&mut self) -> Result<(), String> {
        let sim = &self.project.simulation;
        if self.campaign.is_some() && (!sim.has_goal() || sim.objective.survive) {
            self.mode("play")?;
        } else {
            self.plan_route()?;
        }
        self.campaign_auto = self.campaign.is_some();
        Ok(())
    }

    pub fn advance_autoplay(&mut self) -> Result<(), String> {
        if self.campaign_auto && self.campaign.as_ref().is_some_and(Campaign::has_next) {
            let sim = &self.project.simulation;
            if sim.complete() || (!sim.has_goal() && !sim.failed() && sim.tick >= 60) {
                self.change_level(false)?;
                self.start_autoplay()?;
            }
        }
        Ok(())
    }
}
