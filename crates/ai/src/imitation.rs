//! Deterministic classification trees for learning discrete actions from
//! labeled observations. Training uses exact, axis-aligned Gini splits.
//! Inference is bounded, iterative and allocation-free.
use std::fmt;

pub const MAX_OBSERVATIONS: usize = 14_400;
pub const MAX_CLASSES: usize = 4_096;
pub const MAX_DEPTH: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Example<const N: usize> {
    pub state: [f32; N],
    pub class: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)
)]
pub enum Rule {
    /// The left child is the next rule, the right child is an absolute index.
    Split {
        feature: u8,
        threshold: f32,
        right: usize,
    },
    /// Coverage and agreement refer to the training data, not future outcomes.
    Leaf {
        class: u16,
        matched: u32,
        samples: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prediction {
    pub class: u16,
    pub leaf: usize,
    pub agreement: f32,
    pub samples: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error(pub &'static str);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Error {}

#[derive(Debug, Clone)]
pub struct Classifier<const N: usize> {
    rules: Vec<Rule>,
    depth: usize,
}

impl<const N: usize> Classifier<N> {
    pub fn fit(data: &[Example<N>], max_depth: usize) -> Result<Self, Error> {
        if !(1..=64).contains(&N)
            || !(1..=MAX_OBSERVATIONS).contains(&data.len())
            || max_depth > MAX_DEPTH
        {
            return Err(Error("invalid training set dimensions or tree depth"));
        }
        let mut classes = 0;
        for ex in data {
            if ex.state.iter().any(|x| !x.is_finite()) {
                return Err(Error("training observations must be finite"));
            }
            classes = classes.max(usize::from(ex.class) + 1);
        }
        if classes > MAX_CLASSES {
            return Err(Error("too many action classes"));
        }
        let mut fit = Trainer {
            data,
            rules: Vec::new(),
            counts: vec![0; classes],
            left: vec![0; classes],
        };
        let mut rows: Vec<_> = (0..data.len()).collect();
        fit.build(&mut rows, max_depth);
        Self::from_rules(fit.rules, classes)
    }

    /// Validate a flat preorder file and its label table before any prediction.
    /// Children must partition the parent's range exactly. This rules out
    /// cycles, unreferenced payloads, duplicate branches and missing leaves.
    pub fn from_rules(rules: Vec<Rule>, classes: usize) -> Result<Self, Error> {
        if !(1..=64).contains(&N)
            || !(1..=MAX_CLASSES).contains(&classes)
            || !(1..2 * MAX_OBSERVATIONS).contains(&rules.len())
        {
            return Err(Error("invalid classifier dimensions"));
        }
        let mut stack = vec![(0, rules.len(), 0usize)];
        let mut depth = 0;
        let mut total = 0usize;
        while let Some((start, end, d)) = stack.pop() {
            if d > MAX_DEPTH {
                return Err(Error("decision tree too deep"));
            }
            depth = depth.max(d);
            match rules[start] {
                Rule::Split {
                    feature,
                    threshold,
                    right,
                } => {
                    if usize::from(feature) >= N
                        || !threshold.is_finite()
                        || right <= start + 1
                        || right >= end
                    {
                        return Err(Error("invalid decision split"));
                    }
                    stack.push((right, end, d + 1));
                    stack.push((start + 1, right, d + 1));
                }
                Rule::Leaf {
                    class,
                    matched,
                    samples,
                } => {
                    if start + 1 != end
                        || usize::from(class) >= classes
                        || matched == 0
                        || samples < matched
                        || samples > MAX_OBSERVATIONS as u32
                    {
                        return Err(Error("invalid decision leaf"));
                    }
                    total += samples as usize;
                    if total > MAX_OBSERVATIONS {
                        return Err(Error("too many training rows in decision tree"));
                    }
                }
            }
        }
        Ok(Self { rules, depth })
    }
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }
    pub fn depth(&self) -> usize {
        self.depth
    }
    pub fn predict(&self, state: &[f32; N]) -> Result<Prediction, Error> {
        if state.iter().any(|v| !v.is_finite()) {
            return Err(Error("observation must be finite"));
        }
        let mut i = 0;
        loop {
            match self.rules[i] {
                Rule::Split {
                    feature,
                    threshold,
                    right,
                } => {
                    i = if state[usize::from(feature)] <= threshold {
                        i + 1
                    } else {
                        right
                    }
                }
                Rule::Leaf {
                    class,
                    matched,
                    samples,
                } => {
                    return Ok(Prediction {
                        class,
                        leaf: i,
                        agreement: matched as f32 / samples as f32,
                        samples,
                    });
                }
            }
        }
    }
}

struct Trainer<'a, const N: usize> {
    data: &'a [Example<N>],
    rules: Vec<Rule>,
    counts: Vec<u32>,
    left: Vec<u32>,
}

struct Split {
    feature: usize,
    threshold: f32,
    score: f64,
    balance: usize,
}

impl<const N: usize> Trainer<'_, N> {
    fn build(&mut self, rows: &mut [usize], levels: usize) {
        let mut total_sq = 0i64;
        let (mut class, mut matched) = (0u16, 0u32);
        for &i in rows.iter() {
            self.counts[self.data[i].class as usize] = 0;
        }
        for &i in rows.iter() {
            let label = self.data[i].class;
            let n = &mut self.counts[usize::from(label)];
            total_sq += i64::from(*n) * 2 + 1;
            *n += 1;
            if *n > matched || (*n == matched && label < class) {
                class = label;
                matched = *n;
            }
        }
        let root = self.rules.len();
        self.rules.push(Rule::Leaf {
            class,
            matched,
            samples: rows.len() as u32,
        });
        if levels == 0 || matched as usize == rows.len() {
            return;
        }
        let mut best: Option<Split> = None;
        for feature in 0..N {
            let get = |i: usize| self.data[i].state[feature];
            if rows.iter().all(|&i| get(i) == get(rows[0])) {
                continue;
            }
            rows.sort_unstable_by(|&a, &b| get(a).total_cmp(&get(b)));
            for &i in rows.iter() {
                self.left[self.data[i].class as usize] = 0;
            }
            let mut left_sq = 0i64;
            let mut right_sq = total_sq;
            for j in 1..rows.len() {
                let i = rows[j - 1];
                let k = self.data[i].class as usize;
                let a = i64::from(self.left[k]);
                let b = i64::from(self.counts[k]) - a;
                self.left[k] += 1;
                left_sq += 2 * a + 1;
                right_sq -= 2 * b - 1;
                let (lo, hi) = (get(i), get(rows[j]));
                if lo == hi {
                    continue;
                }
                // For a fixed parent, maximizing the weighted sum of squared
                // class frequencies is equivalent to minimizing Gini impurity.
                let score = left_sq as f64 / j as f64 + right_sq as f64 / (rows.len() - j) as f64;
                let balance = j.min(rows.len() - j);
                if best
                    .as_ref()
                    .is_none_or(|b| score > b.score || (score == b.score && balance > b.balance))
                {
                    let mid = ((f64::from(lo) + f64::from(hi)) * 0.5) as f32;
                    let threshold = if mid < hi { mid } else { lo };
                    best = Some(Split {
                        feature,
                        threshold,
                        score,
                        balance,
                    });
                }
            }
        }
        let Some(split) = best else { return };
        let mut cut = 0;
        for i in 0..rows.len() {
            if self.data[rows[i]].state[split.feature] <= split.threshold {
                rows.swap(cut, i);
                cut += 1;
            }
        }
        let (l, r) = rows.split_at_mut(cut);
        self.build(l, levels - 1);
        self.rules[root] = Rule::Split {
            feature: split.feature as u8,
            threshold: split.threshold,
            right: self.rules.len(),
        };
        self.build(r, levels - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xor_learns_even_when_the_first_split_is_neutral() {
        let data = [[0., 0.], [1., 1.], [0., 1.], [1., 0.]].map(|state| Example {
            state,
            class: u16::from(state[0] != state[1]),
        });
        let tree = Classifier::fit(&data, MAX_DEPTH).unwrap();
        assert_eq!(tree.depth(), 2);
        assert_eq!(tree.rules().len(), 7);
        assert_eq!(tree.predict(&[0.1, 0.9]).unwrap().class, 1);
        assert_eq!(tree.predict(&[0.9, 0.9]).unwrap().class, 0);
        let again = Classifier::fit(&data, MAX_DEPTH).unwrap();
        assert_eq!(tree.rules(), again.rules());
    }
    #[test]
    fn conflicting_samples_report_their_agreement_and_stable_ties() {
        let a = [1, 2, 2, 1].map(|class| Example {
            state: [10.],
            class,
        });
        let tree = Classifier::fit(&a, 4).unwrap();
        assert_eq!(tree.depth(), 0);
        let p = tree.predict(&[10.]).unwrap();
        assert_eq!((p.class, p.agreement, p.samples), (1, 0.5, 4));
        assert!(tree.predict(&[f32::NAN]).is_err());
    }
    #[test]
    fn invalid_model_files_never_reach_inference() {
        let leaf = Rule::Leaf {
            class: 1,
            matched: 1,
            samples: 1,
        };
        let branch = Rule::Split {
            feature: 0,
            threshold: 0.,
            right: 2,
        };
        for rules in [
            vec![],
            vec![leaf, leaf],
            vec![branch, leaf],
            vec![
                Rule::Split {
                    feature: 1,
                    threshold: 0.,
                    right: 2,
                },
                leaf,
                leaf,
            ],
            vec![
                Rule::Split {
                    feature: 0,
                    threshold: 0.,
                    right: 0,
                },
                leaf,
                leaf,
            ],
            vec![Rule::Leaf {
                class: 3,
                matched: 2,
                samples: 1,
            }],
        ] {
            assert!(Classifier::<1>::from_rules(rules, 2).is_err());
        }
        assert!(Classifier::<1>::from_rules(vec![branch, leaf, leaf], 2).is_ok());
    }
    #[test]
    fn adjacent_float_thresholds_keep_both_children_nonempty() {
        let data = [
            Example {
                state: [1.],
                class: 0,
            },
            Example {
                state: [1_f32.next_up()],
                class: 1,
            },
        ];
        let tree = Classifier::fit(&data, 1).unwrap();
        for e in data {
            assert_eq!(tree.predict(&e.state).unwrap().class, e.class);
        }
    }
}
