//! Measure intervals between fixed updates with real presentation included.
//! The simulation clock advances one tick independently of wall time.
use super::App;
use serde_json::json;
use std::time::Instant;

pub struct Benchmark {
    warmup: u64,
    last: Option<Instant>,
    samples: Vec<f64>,
}
impl Benchmark {
    pub fn new(frames: u64) -> Self {
        Self {
            warmup: 60.min(frames / 5),
            last: None,
            samples: Vec::with_capacity(frames as usize),
        }
    }
    pub fn mark(&mut self, completed: u64) {
        if completed < self.warmup {
            return;
        }
        let now = Instant::now();
        if let Some(last) = self.last.replace(now) {
            self.samples.push((now - last).as_secs_f64() * 1000.);
        }
    }
    pub fn report(mut self, app: &App, frames: u64, m: kestrel::RenderMetrics) {
        let n = self.samples.len();
        let ms: f64 = self.samples.iter().sum();
        self.samples.sort_unstable_by(f64::total_cmp);
        let percentile = |p: usize| self.samples.get((p * n).div_ceil(100).saturating_sub(1));
        let sim = &app.project.simulation;
        println!(
            "{}",
            json!({
                "scene":app.project.scene().name(),"campaign":app.campaign.as_ref().map(|c|c.status()),"frames":frames,"measured_frames":n,
                "width":app.view.size.x,"height":app.view.size.y,
                "elapsed_ms":ms,"fps":(ms>0.).then(|| n as f64 * 1000. / ms),
                "p50_ms":percentile(50),"p95_ms":percentile(95),"p99_ms":percentile(99),
                "ticks":sim.tick,"score":sim.score,"complete":sim.complete(),
                "script_faults":sim.faults().count(),"errors":app.notifications,
                "draws":m.draws,"triangles":m.triangles,"post_passes":m.post_passes,
                "shadow_draws":m.shadow_draws,"shadow_triangles":m.shadow_triangles,
            })
        );
    }
}
