use std::collections::VecDeque;
use std::fmt::{self, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::{Clock, Distribution, FrameBudget, FrameTiming};

static NEXT_THREAD: AtomicUsize = AtomicUsize::new(1);
thread_local! {
    static TRACE_THREAD: usize = NEXT_THREAD.fetch_add(1, Ordering::Relaxed);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileError {
    AlreadyRecording,
    NoFrame,
    OpenSpans(usize),
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyRecording => f.write_str("a frame is already recording"),
            Self::NoFrame => f.write_str("no frame is recording"),
            Self::OpenSpans(n) => write!(f, "{n} unfinished spans"),
        }
    }
}

impl std::error::Error for ProfileError {}

/// Inclusive wall time on a logical thread lane. Offsets are relative to frame start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub name: Arc<str>,
    pub thread: usize,
    pub offset: Duration,
    pub duration: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameProfile {
    pub id: u64,
    pub start: Duration,
    pub duration: Duration,
    /// Spans in start order, including nested spans.
    pub spans: Vec<Span>,
    /// Number of spans omitted because the per-frame limit was reached.
    pub dropped_spans: usize,
}

struct ActiveFrame {
    frame: FrameProfile,
    open: usize,
    latest_end: Duration,
}

struct History {
    current: Option<ActiveFrame>,
    next_id: u64,
    frames: VecDeque<Arc<FrameProfile>>,
}

struct Recorder {
    clock: Box<dyn Clock + Send + Sync>,
    max_frames: usize,
    max_spans: usize,
    history: Mutex<History>,
}

/// Thread-safe recorder. Clones can be moved into jobs and share one active
/// frame and a bounded history of completed frames.
#[derive(Clone)]
pub struct FrameProfiler(Arc<Recorder>);

/// Dropping a guard closes its span, including when unwinding a job.
#[must_use = "the span ends when its guard drops"]
pub struct SpanGuard(Option<Recording>);

struct Recording {
    recorder: Arc<Recorder>,
    frame_id: u64,
    slot: usize,
}

impl Drop for SpanGuard {
    fn drop(&mut self) {
        let Some(recording) = &self.0 else { return };
        let recorder = &recording.recorder;
        let now = recorder.clock.now();
        let mut history = recorder.history.lock().unwrap();
        if let Some(active) = &mut history.current
            && active.frame.id == recording.frame_id
        {
            let span = &mut active.frame.spans[recording.slot];
            let start = active.frame.start.saturating_add(span.offset);
            span.duration = now.saturating_sub(start);
            active.latest_end = active.latest_end.max(now.max(start));
            active.open -= 1;
        }
    }
}

impl FrameProfiler {
    #[cfg(not(target_family = "wasm"))]
    pub fn new(max_frames: usize, max_spans: usize) -> Self {
        Self::with_clock(max_frames, max_spans, crate::InstantClock::default())
    }

    /// On wasm, supply a monotonic host clock or simulation clock. A history
    /// capacity of zero still permits reading the frame returned by end_frame.
    pub fn with_clock(
        max_frames: usize,
        max_spans: usize,
        clock: impl Clock + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Recorder {
            clock: Box::new(clock),
            max_frames,
            max_spans,
            history: Mutex::new(History {
                current: None,
                next_id: 0,
                frames: VecDeque::new(),
            }),
        }))
    }

    pub fn begin_frame(&self) -> Result<u64, ProfileError> {
        let start = self.0.clock.now();
        let mut history = self.0.history.lock().unwrap();
        if history.current.is_some() {
            return Err(ProfileError::AlreadyRecording);
        }
        let id = history.next_id;
        history.next_id = id.wrapping_add(1);
        history.current = Some(ActiveFrame {
            frame: FrameProfile {
                id,
                start,
                duration: Duration::ZERO,
                spans: Vec::new(),
                dropped_spans: 0,
            },
            open: 0,
            latest_end: start,
        });
        Ok(id)
    }

    /// Overflow spans are counted but return inert guards. Pass a reused
    /// `Arc<str>` to avoid allocating a name on each invocation.
    pub fn span(&self, name: impl Into<Arc<str>>) -> Result<SpanGuard, ProfileError> {
        let name = name.into();
        let now = self.0.clock.now();
        let thread = TRACE_THREAD.with(|id| *id);
        let mut history = self.0.history.lock().unwrap();
        let active = history.current.as_mut().ok_or(ProfileError::NoFrame)?;
        let frame = &mut active.frame;
        let slot = frame.spans.len();
        if slot >= self.0.max_spans {
            frame.dropped_spans = frame.dropped_spans.saturating_add(1);
            return Ok(SpanGuard(None));
        }
        frame.spans.push(Span {
            name,
            thread,
            offset: now.saturating_sub(frame.start),
            duration: Duration::ZERO,
        });
        active.open += 1;
        Ok(SpanGuard(Some(Recording {
            recorder: self.0.clone(),
            frame_id: frame.id,
            slot,
        })))
    }

    /// Inspect the live frame before deciding whether to schedule optional work.
    pub fn timing(&self, budget: FrameBudget) -> Result<FrameTiming, ProfileError> {
        let now = self.0.clock.now();
        let history = self.0.history.lock().unwrap();
        let active = history.current.as_ref().ok_or(ProfileError::NoFrame)?;
        Ok(budget.measure(
            now.max(active.latest_end)
                .saturating_sub(active.frame.start),
        ))
    }

    /// Fails without closing the frame if any recorded guards are alive.
    pub fn end_frame(&self) -> Result<Arc<FrameProfile>, ProfileError> {
        let now = self.0.clock.now();
        let mut history = self.0.history.lock().unwrap();
        let active = history.current.as_ref().ok_or(ProfileError::NoFrame)?;
        if active.open != 0 {
            return Err(ProfileError::OpenSpans(active.open));
        }
        let ActiveFrame {
            mut frame,
            latest_end,
            ..
        } = history.current.take().unwrap();
        frame.duration = now.max(latest_end).saturating_sub(frame.start);
        let frame = Arc::new(frame);
        if self.0.max_frames != 0 {
            if history.frames.len() == self.0.max_frames {
                history.frames.pop_front();
            }
            history.frames.push_back(frame.clone());
        }
        Ok(frame)
    }

    /// Abandon the current frame. Outstanding guards cannot affect later frames.
    pub fn discard_frame(&self) -> bool {
        self.0.history.lock().unwrap().current.take().is_some()
    }

    /// Snapshot of completed frames, oldest first.
    pub fn frames(&self) -> Vec<Arc<FrameProfile>> {
        self.0
            .history
            .lock()
            .unwrap()
            .frames
            .iter()
            .cloned()
            .collect()
    }

    pub fn frame_stats(&self) -> Option<Distribution> {
        Distribution::from_samples(self.frames().iter().map(|frame| frame.duration))
    }

    /// Each matching span is one sample, even if repeated within a frame.
    pub fn span_stats(&self, name: &str) -> Option<Distribution> {
        let frames = self.frames();
        Distribution::from_samples(
            frames
                .iter()
                .flat_map(|frame| &frame.spans)
                .filter(|span| &*span.name == name)
                .map(|span| span.duration),
        )
    }

    /// Chrome Trace Event JSON. Timestamps are microseconds relative to
    /// the oldest retained frame, with three fractional digits for nanoseconds.
    pub fn chrome_trace(&self) -> String {
        let frames = self.frames();
        let mut json = String::from(r#"{"traceEvents":["#);
        if let Some(first) = frames.first() {
            for (i, frame) in frames.iter().enumerate() {
                if i != 0 {
                    json.push(',');
                }
                let ts = frame.start.saturating_sub(first.start);
                event(&mut json, "Frame", 0, ts, frame.duration, frame.id);
                for span in &frame.spans {
                    json.push(',');
                    event(
                        &mut json,
                        &span.name,
                        span.thread,
                        ts.saturating_add(span.offset),
                        span.duration,
                        frame.id,
                    );
                }
            }
        }
        json.push_str("]}");
        json
    }
}

fn event(
    json: &mut String,
    name: &str,
    thread: usize,
    start: Duration,
    duration: Duration,
    frame: u64,
) {
    json.push_str(r#"{"name":""#);
    for c in name.chars() {
        match c {
            '"' => json.push_str("\\\""),
            '\\' => json.push_str("\\\\"),
            '\x00'..='\x1f' => write!(json, "\\u{:04x}", c as u32).unwrap(),
            _ => json.push(c),
        }
    }
    let category = if thread == 0 { "frame" } else { "task" };
    write!(
        json,
        r#"","cat":"{category}","ph":"X","pid":1,"tid":{thread},"ts":{}.{:03},"dur":{}.{:03},"args":{{"frame":{frame}}}}}"#,
        start.as_micros(), start.subsec_nanos() % 1_000,
        duration.as_micros(), duration.subsec_nanos() % 1_000
    ).unwrap();
}
