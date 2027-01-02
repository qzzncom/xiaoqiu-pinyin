use crate::{
    dictionary::{Dictionary, Pathway, Unit},
    model::Scorer,
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct Choice {
    pub text: String,
    pub end: usize,
    pub score: f32,
    pub(crate) required: u8,
}
impl Choice {
    pub fn new(text: String, end: usize, score: f32) -> Self {
        Self {
            text,
            end,
            score,
            required: 0,
        }
    }
}
#[derive(Default)]
pub struct Decode {
    pub full: Vec<Choice>,
    pub partial: Vec<Choice>,
    pub units: Vec<Unit>,
}

fn best(list: &mut Vec<Choice>, cap: usize) {
    list.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut used = HashSet::with_capacity(cap.min(list.len()));
    // The list is sorted. Once the cap is reached no later choice can win.
    list.retain(|x| used.len() < cap && used.insert(x.text.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_highest_scoring_unique_choices_in_stable_order() {
        let candidates = vec![
            Choice::new("同".into(), 1, 1.),
            Choice::new("铜".into(), 2, 2.),
            Choice::new("同".into(), 3, 3.),
            Choice::new("童".into(), 4, 2.),
            Choice::new("桶".into(), 5, 0.),
        ];
        for cap in 0..=5 {
            let mut list = candidates.clone();
            best(&mut list, cap);
            assert_eq!(
                list.iter().map(|x| x.end).collect::<Vec<_>>(),
                [3, 2, 4, 5][..cap.min(4)]
            );
        }
    }
}

// Word lattice. Keep the whole input and partial choices separate so a
// correction can consume just the first one or two syllables.
pub fn decode(dict: &Dictionary, raw: &str) -> Decode {
    decode_fuzzy(dict, raw, 0)
}
pub(crate) fn decode_fuzzy(dict: &Dictionary, raw: &str, mask: u8) -> Decode {
    let paths = dict.split_fuzzy(raw, mask);
    let Some(primary) = paths.first() else {
        return Decode::default();
    };
    let lexicon = dict.view();
    let mut d = Decode {
        units: primary.units.clone(),
        ..Default::default()
    };
    for (idx, Pathway { units, .. }) in paths.iter().enumerate() {
        let n = units.len();
        if n == 0 {
            continue;
        }
        let mut at = vec![Vec::new(); n + 1];
        at[0].push(Choice::new(String::new(), 0, 0.));
        let penalty = (paths[idx].cost - primary.cost) * 4.0;
        for from in 0..n {
            if at[from].is_empty() {
                continue;
            }
            let mut paths = std::mem::take(&mut at[from]);
            best(&mut paths, if idx == 0 { 24 } else { 5 });
            for to in from + 1..=n.min(from + 8) {
                let size = to - from;
                let count = if from == 0 && size == n {
                    100
                } else if from == 0 && idx == 0 {
                    30
                } else {
                    10
                };
                let span = &units[from..to];
                // A whole string of initials is very ambiguous. Exact shortcuts
                // have their own slots in the menu, behind the normal winner.
                let words = if size == n && span.iter().all(|u| u.short) {
                    dict.lookup(span, count)
                } else {
                    lexicon.lookup(span, count)
                };
                for (k, w) in words.iter().enumerate() {
                    let weight = w.weight().ln() - 18.7;
                    if idx == 0 && from == 0 && to < n && to <= 5 && (to <= 2 || k < 4) {
                        d.partial.push(Choice {
                            text: w.text.to_string(),
                            end: units[to - 1].end,
                            score: weight + (size as f32) * 1.6,
                            required: w.required,
                        });
                    }
                    if k > 9 && (from != 0 || to != n) {
                        continue;
                    }
                    for p in &paths {
                        let mut text = String::with_capacity(p.text.len() + w.text.len());
                        text.push_str(&p.text);
                        text.push_str(w.text);
                        at[to].push(Choice {
                            text,
                            end: raw.len(),
                            score: p.score + weight,
                            required: p.required | w.required,
                        });
                    }
                }
            }
        }
        for mut c in at.pop().unwrap() {
            c.score -= penalty;
            d.full.push(c);
        }
    }
    best(&mut d.full, 100);
    best(&mut d.partial, 56);
    d
}

pub fn alphabet(dict: &Dictionary, unit: &Unit) -> Vec<(char, f32)> {
    let mut freq = HashMap::<char, f32>::new();
    for w in dict.view().lookup(std::slice::from_ref(unit), 480) {
        if let Some(c) = w.text.chars().next() {
            freq.entry(c)
                .and_modify(|v| *v = (*v).max(w.weight()))
                .or_insert(w.weight());
        }
    }
    let mut items = freq.into_iter().collect::<Vec<_>>();
    items.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    items.truncate(if unit.short { 256 } else { 120 });
    items
        .into_iter()
        .map(|(c, f)| {
            // Rare readings should survive, but not dominate common pronunciations.
            let prior = (f.ln() - 10.2).min(0.) * 0.27;
            (c, prior)
        })
        .collect()
}

pub fn glossary_scores(
    model: &mut Scorer,
    ctx: &str,
    pool: &[Choice],
    units: &[Unit],
) -> Result<Vec<(String, f32)>, String> {
    let texts = pool.iter().map(|c| c.text.clone()).collect::<Vec<_>>();
    let scores = model.score_spelling(ctx, &texts, |i| units.get(i).is_some_and(|u| u.short))?;
    Ok(texts.into_iter().zip(scores).collect())
}

// Incremental character beam. Reuse a step only if its context, complete
// syllable and abbreviated/full interpretation have not changed.
#[derive(Default)]
pub struct Beam {
    revision: u64,
    ctx: String,
    history: Vec<(Unit, Vec<(String, f32)>)>,
}
impl Beam {
    pub fn predict(
        &mut self,
        model: &mut Scorer,
        dict: &Dictionary,
        ctx: &str,
        units: &[Unit],
        stale: impl Fn() -> bool,
    ) -> Result<Vec<(String, f32)>, String> {
        let revision = dict.revision();
        if self.ctx != ctx || self.revision != revision {
            self.revision = revision;
            self.ctx = ctx.into();
            self.history.clear();
        }
        let same = self
            .history
            .iter()
            .zip(units)
            .take_while(|(a, b)| a.0 == **b)
            .count();
        self.history.truncate(same);
        let mut paths = self
            .history
            .last()
            .map(|h| h.1.clone())
            .unwrap_or_else(|| vec![(String::new(), 0.)]);
        for u in &units[same..] {
            if stale() {
                return Ok(vec![]);
            }
            let options = alphabet(dict, u);
            if options.is_empty() {
                return Ok(vec![]);
            }
            let chars = options.iter().map(|x| x.0).collect::<Vec<_>>();
            let prefix = paths.iter().map(|x| x.0.clone()).collect::<Vec<_>>();
            let logits = model.next_spelling(ctx, &prefix, &chars, u.short)?;
            let mut stack = Vec::with_capacity(options.len() * paths.len());
            for (i, row) in logits.iter().enumerate() {
                for (j, &score) in row.iter().enumerate() {
                    if score > -29.9 {
                        stack.push((i, options[j].0, paths[i].1 + score + options[j].1));
                    }
                }
            }
            if stack.is_empty() {
                return Ok(vec![]);
            }
            let cmp = |a: &(usize, char, f32), b: &(usize, char, f32)| b.2.total_cmp(&a.2);
            if stack.len() > 22 {
                stack.select_nth_unstable_by(22, cmp);
                stack.truncate(22);
            }
            stack.sort_by(cmp);
            paths = stack
                .into_iter()
                .map(|(i, c, score)| {
                    let mut s = prefix[i].clone();
                    s.push(c);
                    (s, score)
                })
                .collect();
            self.history.push((u.clone(), paths.clone()));
        }
        Ok(paths)
    }
}
