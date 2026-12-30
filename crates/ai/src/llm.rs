//! Transport-free adapter for untrusted model choices. The host sends a request
//! and routes the reply back to the same adapter with its original request ID.
//! The entire reply must be a JSON pair `[request_id, zero_based_choice]`.
//! Only prebound local actions can be returned. No model text is executed.

use crate::{Decision, Trace};
use glam::Vec3;
use serde_json::{Map, Value, json};
use std::{
    collections::{HashSet, VecDeque},
    fmt,
};

/// Hard schema bounds also limit temporary allocation during encoding.
pub const MAX_OBSERVATIONS: usize = 64;
pub const MAX_CHOICES: usize = 32;
pub const MAX_NAME_BYTES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Rolling simulation tick window. Requests expire independently of quota.
    pub window_ticks: u64,
    pub calls_per_window: u16,
    /// A response at age >= ttl_ticks is late.
    pub ttl_ticks: u64,
    pub request_bytes: usize,
    pub reply_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            window_ticks: 60,
            calls_per_window: 4,
            ttl_ticks: 30,
            request_bytes: 4096,
            reply_bytes: 128,
        }
    }
}

/// Only explicitly supplied values cross the boundary. No free-form strings,
/// blackboard reflection, filenames, tokens or model configuration.
#[derive(Debug, Clone, Copy)]
pub enum Reading {
    Flag(bool),
    Count(i64),
    Number(f32),
    Entity(u64),
    Position(Vec3),
}

impl Reading {
    fn encode(self) -> Result<Value, AdapterError> {
        Ok(match self {
            Self::Flag(x) => json!(x),
            Self::Count(x) => json!(x),
            Self::Number(x) if x.is_finite() => json!(x),
            Self::Position(x) if x.is_finite() => json!(x.to_array()),
            Self::Entity(x) => json!(x),
            _ => return Err(AdapterError::NonFinite),
        })
    }
}

/// Only the name and target are serialized. The action stays in memory.
#[derive(Debug)]
pub struct Offer<A> {
    pub name: &'static str,
    pub target: Option<u64>,
    pub action: A,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub id: u64,
    pub json: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterError {
    InvalidLimits,
    TimeReversed,
    Busy,
    RateLimited,
    IdExhausted,
    InvalidCount,
    InvalidName,
    Duplicate,
    NonFinite,
    RequestTooLarge,
    UnknownRequest,
    Expired,
    ReplyTooLarge,
    MalformedReply,
    MismatchedId,
    InvalidChoice,
    Disallowed,
    Cancelled,
}

impl fmt::Display for AdapterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidLimits => "all adapter limits must be positive",
            Self::TimeReversed => "simulation tick moved backwards",
            Self::Busy => "a decision is already pending",
            Self::RateLimited => "rolling request budget exhausted",
            Self::IdExhausted => "no more request IDs",
            Self::InvalidCount => "too many observations or invalid number of choices",
            Self::InvalidName => "expected a short ASCII identifier",
            Self::Duplicate => "duplicate observation or action and target pair",
            Self::NonFinite => "observation is not finite",
            Self::RequestTooLarge => "request exceeds byte budget",
            Self::UnknownRequest => "unknown or already consumed request",
            Self::Expired => "decision deadline passed",
            Self::ReplyTooLarge => "reply exceeds byte budget",
            Self::MalformedReply => "expected a JSON pair of unsigned integers",
            Self::MismatchedId => "reply ID does not match request",
            Self::InvalidChoice => "action index out of range",
            Self::Disallowed => "action no longer legal in current world",
            Self::Cancelled => "request cancelled",
        })
    }
}
impl std::error::Error for AdapterError {}

struct Pending<A> {
    id: u64,
    tick: u64,
    actions: Vec<A>,
}

/// Use one instance per session. IDs are local to this adapter. The host must
/// preserve the session association when routing replies, including after resets.
pub struct Adapter<A> {
    limits: Limits,
    last_id: u64,
    now: u64,
    sent: VecDeque<u64>,
    pending: Option<Pending<A>>,
}

impl<A> Adapter<A> {
    pub fn new(limits: Limits) -> Result<Self, AdapterError> {
        if limits.window_ticks == 0
            || limits.calls_per_window == 0
            || limits.ttl_ticks == 0
            || limits.request_bytes == 0
            || limits.reply_bytes == 0
        {
            return Err(AdapterError::InvalidLimits);
        }
        Ok(Self {
            limits,
            last_id: 0,
            now: 0,
            sent: VecDeque::new(),
            pending: None,
        })
    }

    fn advance_clock(&mut self, now: u64) -> Result<(), AdapterError> {
        if now < self.now {
            return Err(AdapterError::TimeReversed);
        }
        self.now = now;
        while self
            .sent
            .front()
            .is_some_and(|&tick| now - tick >= self.limits.window_ticks)
        {
            self.sent.pop_front();
        }
        Ok(())
    }

    /// Issues at most one request at a time. Only a successful issue consumes a
    /// call. Dropped, cancelled or invalid responses never refund it.
    pub fn issue(
        &mut self,
        now: u64,
        observations: &[(&str, Reading)],
        offers: Vec<Offer<A>>,
        trace: &mut Trace,
    ) -> Result<Request, AdapterError> {
        let result = self.try_issue(now, observations, offers, trace);
        match &result {
            Ok(request) => trace.record(Decision::Requested {
                id: request.id,
                bytes: request.json.len(),
            }),
            Err(reason) => trace.record(Decision::Rejected {
                id: None,
                reason: *reason,
            }),
        }
        result
    }

    fn try_issue(
        &mut self,
        now: u64,
        observations: &[(&str, Reading)],
        offers: Vec<Offer<A>>,
        trace: &mut Trace,
    ) -> Result<Request, AdapterError> {
        self.advance_clock(now)?;
        if let Some(pending) = &self.pending {
            if now - pending.tick < self.limits.ttl_ticks {
                return Err(AdapterError::Busy);
            }
            trace.record(Decision::Rejected {
                id: Some(pending.id),
                reason: AdapterError::Expired,
            });
            self.pending = None;
        }
        if self.sent.len() >= usize::from(self.limits.calls_per_window) {
            return Err(AdapterError::RateLimited);
        }
        let id = self
            .last_id
            .checked_add(1)
            .ok_or(AdapterError::IdExhausted)?;
        let json = encode(id, observations, &offers)?;
        if json.len() > self.limits.request_bytes {
            return Err(AdapterError::RequestTooLarge);
        }
        self.pending = Some(Pending {
            id,
            tick: now,
            actions: offers.into_iter().map(|offer| offer.action).collect(),
        });
        self.sent.push_back(now);
        self.last_id = id;
        Ok(Request { id, json })
    }

    /// `id` comes from the local request, independently of the untrusted body.
    /// A routed response consumes its request, even if validation fails. Late
    /// packets for other requests never consume the current choice.
    pub fn resolve(
        &mut self,
        now: u64,
        id: u64,
        reply: &[u8],
        still_allowed: impl FnOnce(&A) -> bool,
        trace: &mut Trace,
    ) -> Result<A, AdapterError> {
        let result = self.try_resolve(now, id, reply, still_allowed);
        match result {
            Ok((choice, action)) => {
                trace.record(Decision::Accepted { id, choice });
                Ok(action)
            }
            Err(reason) => {
                trace.record(Decision::Rejected {
                    id: Some(id),
                    reason,
                });
                Err(reason)
            }
        }
    }

    fn try_resolve(
        &mut self,
        now: u64,
        id: u64,
        reply: &[u8],
        still_allowed: impl FnOnce(&A) -> bool,
    ) -> Result<(usize, A), AdapterError> {
        self.advance_clock(now)?;
        let mut pending = self
            .pending
            .take_if(|p| p.id == id)
            .ok_or(AdapterError::UnknownRequest)?;
        if now - pending.tick >= self.limits.ttl_ticks {
            return Err(AdapterError::Expired);
        }
        if reply.len() > self.limits.reply_bytes {
            return Err(AdapterError::ReplyTooLarge);
        }
        let (echo, choice): (u64, u64) =
            serde_json::from_slice(reply).map_err(|_| AdapterError::MalformedReply)?;
        if echo != id {
            return Err(AdapterError::MismatchedId);
        }
        let choice = usize::try_from(choice).map_err(|_| AdapterError::InvalidChoice)?;
        let action = pending
            .actions
            .get(choice)
            .ok_or(AdapterError::InvalidChoice)?;
        if !still_allowed(action) {
            return Err(AdapterError::Disallowed);
        }
        Ok((choice, pending.actions.swap_remove(choice)))
    }

    pub fn cancel(&mut self, id: u64, trace: &mut Trace) -> bool {
        if self.pending.take_if(|p| p.id == id).is_none() {
            return false;
        }
        trace.record(Decision::Rejected {
            id: Some(id),
            reason: AdapterError::Cancelled,
        });
        true
    }
}

fn check_name(name: &str) -> Result<(), AdapterError> {
    if name.len() > MAX_NAME_BYTES
        || !name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(AdapterError::InvalidName);
    }
    Ok(())
}

fn encode<A>(
    id: u64,
    observations: &[(&str, Reading)],
    offers: &[Offer<A>],
) -> Result<String, AdapterError> {
    if observations.len() > MAX_OBSERVATIONS || !(1..=MAX_CHOICES).contains(&offers.len()) {
        return Err(AdapterError::InvalidCount);
    }
    let mut readings = Map::new();
    for &(name, value) in observations {
        check_name(name)?;
        if readings.insert(name.into(), value.encode()?).is_some() {
            return Err(AdapterError::Duplicate);
        }
    }
    let mut seen = HashSet::new();
    let mut choices = Vec::with_capacity(offers.len());
    for offer in offers {
        check_name(offer.name)?;
        if !seen.insert((offer.name, offer.target)) {
            return Err(AdapterError::Duplicate);
        }
        choices.push(json!([offer.name, offer.target]));
    }
    Ok(json!({"id": id, "observations": readings, "choices": choices}).to_string())
}
