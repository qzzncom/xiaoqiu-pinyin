//! Fit only a small set of output rows, using the frozen Core ML hidden states.
//! Optimize next-character cross entropy plus an auxiliary same-pinyin loss.
use crate::{
    corpus::han,
    head::{adjust, Head, LIMIT, WIDTH},
    reading::Readings,
};
use std::collections::{HashMap, HashSet};
use xiaoqiu::{engine::HISTORY_CHARS, model::Scorer};
pub const EPOCHS: usize = 4;
const BATCH: usize = 64;
const AUX_WEIGHT: f32 = 0.7;
const FIXED: usize = usize::MAX;

struct Alt {
    ch: char,
    row: usize, // FIXED denotes an unmodified logit
    score: f32,
}
struct Target {
    row: usize,
    logp: f32,
    mass: Vec<f32>,
    group: Vec<Alt>,
    correct: usize,
}
pub struct Samples {
    x: Vec<f32>,
    y: Vec<Target>,
}

// Never cross paragraph boundaries. A target occurs exactly once, regardless
// of overlap. Validation gets the same committed history limit as the IME.
fn windows(texts: &[String], validation: bool) -> (Vec<String>, Vec<usize>) {
    let mut batches = vec![];
    let mut prefixes = vec![];
    for line in texts {
        let chars: Vec<_> = line.chars().collect();
        let mut pos = 0;
        while pos < chars.len() {
            let width = if pos == 0 {
                HISTORY_CHARS + 1
            } else if validation {
                1
            } else {
                HISTORY_CHARS / 2
            };
            let end = (pos + width).min(chars.len());
            let start = end.saturating_sub(HISTORY_CHARS + 1);
            batches.push(chars[start..end].iter().collect());
            prefixes.push(pos - start);
            pos = end;
        }
    }
    (batches, prefixes)
}

impl Samples {
    pub fn collect(
        model: &mut Scorer,
        readings: &Readings,
        rows: &[char],
        texts: &[String],
        validation: bool,
    ) -> Result<Self, String> {
        let index: HashMap<_, _> = rows
            .iter()
            .copied()
            .enumerate()
            .map(|(i, c)| (c, i))
            .collect();
        let id = |c: &char| index.get(c).copied().unwrap_or(FIXED);
        let known: HashSet<_> = texts
            .iter()
            .flat_map(|s| s.chars())
            .filter(|&c| han(c) && model.known(c))
            .collect();
        let capacity = texts
            .iter()
            .map(|s| s.chars().filter(|c| known.contains(c)).count())
            .sum::<usize>();
        let mut x = Vec::with_capacity(capacity * WIDTH);
        let mut y = Vec::with_capacity(capacity);
        let (batches, prefixes) = windows(texts, validation);
        model
            .trace(&batches, &prefixes, |h, ch, logp| {
                if !known.contains(&ch) {
                    return;
                }
                x.extend_from_slice(h);
                x.push(1.);
                let mut correct = FIXED;
                let mut group = vec![];
                if let Some(g) = readings.group(ch) {
                    for &(c, prior) in g {
                        if c == ch {
                            correct = group.len();
                        }
                        group.push(Alt {
                            ch: c,
                            row: id(&c),
                            score: logp(c) + prior,
                        });
                    }
                }
                let mut mass: Vec<_> = rows.iter().map(|&c| logp(c).exp()).collect();
                // The export returns a half-precision log partition. Handle small
                // upward rounding errors without creating negative remaining mass.
                let sum: f32 = mass.iter().sum();
                if sum > 1. {
                    for p in &mut mass {
                        *p /= sum;
                    }
                }
                y.push(Target {
                    row: id(&ch),
                    logp: logp(ch),
                    mass,
                    group,
                    correct,
                });
            })
            .map_err(|_| "提取模型特征失败，请检查小秋模型资源")?;
        if y.is_empty() || !x.iter().all(|v| v.is_finite()) {
            return Err("未取得足够的有效汉字特征".into());
        }
        Ok(Self { x, y })
    }
    pub fn len(&self) -> usize {
        self.y.len()
    }
}

fn correction(d: &[f32], i: usize) -> f32 {
    if i == FIXED {
        0.
    } else {
        d[i]
    }
}

impl Target {
    // New normalizer relative to the old one, including all unchanged tokens.
    fn partition(&self, d: &[f32]) -> f32 {
        1. + self
            .mass
            .iter()
            .zip(d)
            .map(|(p, v)| p * v.exp_m1())
            .sum::<f32>()
    }
    fn grad(&self, raw: &[f32], out: &mut [f32]) {
        let mut buf = [0.; crate::head::MAX_ROWS];
        let d = &mut buf[..raw.len()];
        for (v, &z) in d.iter_mut().zip(raw) {
            *v = adjust(z);
        }
        let denom = self.partition(d);
        for (i, g) in out.iter_mut().enumerate() {
            *g = self.mass[i] * d[i].exp() / denom - f32::from(i == self.row);
        }
        if self.correct != FIXED {
            let score = |a: &Alt| a.score + correction(d, a.row);
            let peak = self
                .group
                .iter()
                .map(score)
                .fold(f32::NEG_INFINITY, f32::max);
            let z: f32 = self.group.iter().map(|a| (score(a) - peak).exp()).sum();
            for (j, a) in self.group.iter().enumerate() {
                if a.row != FIXED {
                    out[a.row] +=
                        AUX_WEIGHT * ((score(a) - peak).exp() / z - f32::from(j == self.correct));
                }
            }
        }
        for (g, v) in out.iter_mut().zip(d) {
            *g *= 1. - (*v / LIMIT).powi(2);
        }
    }
}

// SGEMM for a full mini-batch; Accelerate is already linked by ModelBridge.
unsafe extern "C" {
    fn cblas_sgemm(
        layout: i32,
        ta: i32,
        tb: i32,
        m: i32,
        n: i32,
        k: i32,
        alpha: f32,
        a: *const f32,
        lda: i32,
        b: *const f32,
        ldb: i32,
        beta: f32,
        c: *mut f32,
        ldc: i32,
    );
}
const ROW_MAJOR: i32 = 101;
const N: i32 = 111;
const T: i32 = 112;

pub fn fit(rows: Vec<char>, mut train: Samples) -> Head {
    let mut head = Head::fit_scaler(rows, &train.x);
    for x in train.x.chunks_exact_mut(WIDTH) {
        head.normalize(x);
    }
    let k = head.chars.len();
    let mut m = vec![0.; k * WIDTH];
    let mut v = m.clone();
    let mut grad = m.clone();
    let mut batch_x = vec![0.; BATCH * WIDTH];
    let mut logits = vec![0.; BATCH * k];
    let mut dz = logits.clone();
    let mut order: Vec<_> = (0..train.len()).collect();
    let mut seed = 731u64;
    let mut t = 0;
    for _ in 0..EPOCHS {
        for i in (1..order.len()).rev() {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            order.swap(i, (seed >> 32) as usize % (i + 1));
        }
        for batch in order.chunks(BATCH) {
            let b = batch.len();
            for (&i, x) in batch.iter().zip(batch_x.chunks_exact_mut(WIDTH)) {
                x.copy_from_slice(&train.x[i * WIDTH..(i + 1) * WIDTH]);
            }
            // SAFETY: X is b x WIDTH, W is k x WIDTH, logits is b x k.
            // b <= BATCH, k <= MAX_ROWS. Inputs and output have separate owners.
            unsafe {
                cblas_sgemm(
                    ROW_MAJOR,
                    N,
                    T,
                    b as i32,
                    k as i32,
                    WIDTH as i32,
                    1.,
                    batch_x.as_ptr(),
                    WIDTH as i32,
                    head.weights.as_ptr(),
                    WIDTH as i32,
                    0.,
                    logits.as_mut_ptr(),
                    k as i32,
                );
            }
            for (j, &i) in batch.iter().enumerate() {
                train.y[i].grad(&logits[j * k..(j + 1) * k], &mut dz[j * k..(j + 1) * k]);
            }
            // SAFETY: dZ^T (k x b) times X (b x WIDTH) yields k x WIDTH.
            unsafe {
                cblas_sgemm(
                    ROW_MAJOR,
                    T,
                    N,
                    k as i32,
                    WIDTH as i32,
                    b as i32,
                    1. / b as f32,
                    dz.as_ptr(),
                    k as i32,
                    batch_x.as_ptr(),
                    WIDTH as i32,
                    0.,
                    grad.as_mut_ptr(),
                    WIDTH as i32,
                );
            }
            t += 1;
            let lr = 0.025 * (1. - 0.999f32.powi(t)).sqrt() / (1. - 0.9f32.powi(t));
            for (j, w) in head.weights.iter_mut().enumerate() {
                let g = grad[j];
                m[j] = 0.9 * m[j] + 0.1 * g;
                v[j] = 0.999 * v[j] + 0.001 * g * g;
                *w = *w * 0.9995 - lr * m[j] / (v[j].sqrt() + 1e-7);
            }
        }
    }
    head
}

#[derive(Default)]
pub struct Metrics {
    pub nll: [f64; 2],
    pub top1: [f64; 2],
    pub eligible: usize,
    pub wins: usize,
    pub losses: usize,
}

pub fn evaluate(head: &Head, valid: &Samples) -> Metrics {
    let mut result = Metrics::default();
    for (x, y) in valid.x.chunks_exact(WIDTH).zip(&valid.y) {
        let d = head.predict(x[..WIDTH - 1].try_into().unwrap());
        result.nll[0] -= y.logp as f64;
        result.nll[1] -= (y.logp + correction(&d, y.row) - y.partition(&d).ln()) as f64;
        if y.correct == FIXED {
            continue;
        }
        result.eligible += 1;
        let score = |j: usize, personal: bool| {
            let a = &y.group[j];
            a.score + if personal { correction(&d, a.row) } else { 0. }
        };
        let hit = |personal| {
            let best = score(y.correct, personal);
            (0..y.group.len()).all(|j| {
                best.total_cmp(&score(j, personal))
                    .then(y.group[j].ch.cmp(&y.group[y.correct].ch))
                    .is_ge()
            })
        };
        let before = hit(false);
        let after = hit(true);
        result.top1[0] += u8::from(before) as f64;
        result.top1[1] += u8::from(after) as f64;
        result.wins += usize::from(after && !before);
        result.losses += usize::from(before && !after);
    }
    for s in &mut result.nll {
        *s /= valid.len() as f64;
    }
    for s in &mut result.top1 {
        *s /= result.eligible.max(1) as f64;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn context_is_bounded_and_targets_are_unique() {
        let texts = [
            "甲乙丙丁戊己庚辛壬癸，春夏秋冬。".repeat(7),
            "今天也去开窑".into(),
        ];
        for validation in [false, true] {
            let (batches, skip) = windows(&texts, validation);
            let mut targets = String::new();
            let mut contexts = vec![];
            for (s, n) in batches.iter().zip(skip) {
                let v: Vec<char> = s.chars().collect();
                assert!(v.len() <= HISTORY_CHARS + 1);
                for i in n..v.len() {
                    targets.push(v[i]);
                    contexts.push(v[..i].to_vec());
                }
            }
            assert_eq!(targets, texts.concat());
            if validation {
                let mut prompts = contexts.iter();
                for para in &texts {
                    let ch: Vec<_> = para.chars().collect();
                    for i in 0..ch.len() {
                        assert_eq!(
                            prompts.next().unwrap(),
                            &ch[i.saturating_sub(HISTORY_CHARS)..i]
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn combined_gradient_matches_finite_difference() {
        // Two tuned logits, one fixed homophone and unobserved vocabulary mass.
        for (row, correct) in [(0, 0), (FIXED, 1)] {
            let y = Target {
                row,
                logp: -2.,
                mass: vec![0.17, 0.43],
                group: vec![
                    Alt {
                        ch: '窑',
                        row: 0,
                        score: -2.,
                    },
                    Alt {
                        ch: '药',
                        row: FIXED,
                        score: -0.9,
                    },
                    Alt {
                        ch: '要',
                        row: 1,
                        score: -1.3,
                    },
                ],
                correct,
            };
            assert_eq!(y.partition(&[0., 0.]), 1.);
            let loss = |r: [f32; 2]| {
                let d = r.map(adjust);
                let scores: Vec<_> = y
                    .group
                    .iter()
                    .map(|a| a.score + correction(&d, a.row))
                    .collect();
                -y.logp - correction(&d, y.row)
                    + y.partition(&d).ln()
                    + AUX_WEIGHT
                        * (scores.iter().map(|s| s.exp()).sum::<f32>().ln() - scores[y.correct])
            };
            let z = [1.4, -0.35];
            let mut grad = [0.; 2];
            y.grad(&z, &mut grad);
            for j in 0..2 {
                let mut a = z;
                let mut b = z;
                a[j] += 0.001;
                b[j] -= 0.001;
                assert!(((loss(a) - loss(b)) / 0.002 - grad[j]).abs() < 0.0005);
            }
        }
    }
    #[test]
    fn learns_a_contextual_preference_even_with_equal_counts() {
        let mut samples = Samples {
            x: vec![],
            y: vec![],
        };
        for i in 0..128 {
            let row = i % 2;
            let sign = if row == 0 { 1. } else { -1. };
            samples.x.extend([sign; WIDTH - 1]);
            samples.x.push(1.);
            samples.y.push(Target {
                row,
                logp: 0.5f32.ln(),
                mass: vec![0.5, 0.5],
                group: vec![],
                correct: FIXED,
            });
        }
        let head = fit(vec!['釉', '油'], samples);
        let positive = head.predict(&[1.; WIDTH - 1]);
        let negative = head.predict(&[-1.; WIDTH - 1]);
        assert!(positive[0] > positive[1] && negative[0] < negative[1]);
        assert!(positive
            .into_iter()
            .chain(negative)
            .all(|v| v.abs() <= LIMIT));
    }
}
