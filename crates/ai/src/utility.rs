//! Utility selection over borrowed candidate lists. Scores multiply normalized
//! responses by a nonnegative weight. A zero response vetoes the candidate.
use crate::{Decision, Trace};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Curve {
    Linear,
    Inverse,
    SmoothStep,
    /// Positive finite exponent.
    Power(f32),
    /// One at or above the normalized threshold, zero below it.
    Threshold(f32),
}

impl Curve {
    pub fn evaluate(self, input: f32) -> Option<f64> {
        if !(0.0..=1.0).contains(&input) {
            return None;
        }
        let x = f64::from(input);
        Some(match self {
            Self::Linear => x,
            Self::Inverse => 1.0 - x,
            Self::SmoothStep => x * x * (3.0 - 2.0 * x),
            Self::Power(p) if p.is_finite() && p > 0.0 => x.powf(f64::from(p)),
            Self::Threshold(t) if (0.0..=1.0).contains(&t) => {
                if input >= t {
                    1.0
                } else {
                    0.0
                }
            }
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Candidate<'a> {
    pub weight: f32,
    /// Normalized input and its response curve. An empty list scores the weight.
    pub terms: &'a [(f32, Curve)],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Winner {
    pub index: usize,
    pub score: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UtilityError {
    Margin,
    Incumbent,
    Weight { candidate: usize },
    Term { candidate: usize, term: usize },
}

impl fmt::Display for UtilityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Margin => f.write_str("margin must be finite and nonnegative"),
            Self::Incumbent => f.write_str("incumbent index out of range"),
            Self::Weight { candidate } => write!(f, "invalid weight on candidate {candidate}"),
            Self::Term { candidate, term } => {
                write!(f, "invalid term {term} on candidate {candidate}")
            }
        }
    }
}
impl std::error::Error for UtilityError {}

/// Selects the highest positive score, preferring the first tie. An eligible
/// incumbent stays selected unless a challenger wins by more than `margin`
/// in absolute score units. Returns None if no candidate is eligible.
pub fn select(
    candidates: &[Candidate<'_>],
    incumbent: Option<usize>,
    margin: f32,
    trace: &mut Trace,
) -> Result<Option<Winner>, UtilityError> {
    if !margin.is_finite() || margin < 0.0 {
        return Err(UtilityError::Margin);
    }
    if incumbent.is_some_and(|i| i >= candidates.len()) {
        return Err(UtilityError::Incumbent);
    }
    let mut best: Option<Winner> = None;
    let mut current = None;
    for (index, candidate) in candidates.iter().enumerate() {
        if !candidate.weight.is_finite() || candidate.weight < 0.0 {
            return Err(UtilityError::Weight { candidate: index });
        }
        let mut score = f64::from(candidate.weight);
        for (term, &(input, curve)) in candidate.terms.iter().enumerate() {
            score *= curve.evaluate(input).ok_or(UtilityError::Term {
                candidate: index,
                term,
            })?;
        }
        trace.record(Decision::Score {
            candidate: index,
            score,
        });
        if score > 0.0 {
            let choice = Winner { index, score };
            if best.is_none_or(|winner| score > winner.score) {
                best = Some(choice);
            }
            if Some(index) == incumbent {
                current = Some(choice);
            }
        }
    }
    if let (Some(old), Some(challenger)) = (current, best)
        && challenger.score - old.score <= f64::from(margin)
    {
        best = Some(old);
    }
    trace.record(Decision::Selected {
        candidate: best.map(|winner| winner.index),
    });
    Ok(best)
}
