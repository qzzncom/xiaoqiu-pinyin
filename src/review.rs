//! Revision of our own, still-contiguous commits. Never accepts arbitrary client
//! prose as a model input. Only an exact phonetic match can become a proposal.
use crate::{
    clef::{Config, Verdict},
    dictionary::{Dictionary, Unit},
    model::Scorer,
    scheduler::Worker,
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{channel, Receiver, Sender},
        Arc,
    },
    time::{Duration, Instant},
};

const MAX_CHARS: usize = 512;
#[derive(Clone)]
pub struct Source {
    pub raw: String,
    pub choices: Vec<String>,
}
#[derive(Clone)]
struct Entry {
    start: usize, // byte offset into buffer
    word: String,
    source: Source,
    fixed: bool,
}
#[derive(Clone, Default)]
struct Document {
    text: String,
    entries: Vec<Entry>,
}
#[derive(Clone, Debug)]
struct Edit {
    index: usize,
    before: String,
    after: String,
    automatic: bool,
    margin: f32,
    lift: f32,
    gain: f32,
    lexical: bool,
}
enum Outcome {
    Unchanged,
    Veto,
    Change(Edit),
}
pub struct Review {
    doc: Document,
    generation: Arc<AtomicU64>,
    pending: Option<Receiver<Outcome>>,
    offered: Option<Edit>,
    applied: bool,
    pub enabled: bool,
}
impl Default for Review {
    fn default() -> Self {
        Self {
            doc: Document::default(),
            generation: Arc::new(AtomicU64::new(0)),
            pending: None,
            offered: None,
            applied: false,
            enabled: true,
        }
    }
}
impl Drop for Review {
    fn drop(&mut self) {
        self.cancel()
    }
}
impl Review {
    pub fn cancel(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.pending = None;
        self.offered = None;
        self.applied = false;
    }
    pub fn clear(&mut self) {
        self.cancel();
        self.doc = Document::default();
    }
    pub fn commit(&mut self, text: &str, source: Option<Source>) {
        if !self.enabled || text.is_empty() {
            return;
        }
        self.cancel();
        let word = text.trim_end_matches(is_punct);
        if !word.chars().all(han) || text.chars().count() > MAX_CHARS {
            self.clear();
            return;
        }
        if self.doc.text.chars().count() + text.chars().count() > MAX_CHARS
            || self.doc.entries.len() >= 96
        {
            self.clear();
        }
        if let Some(source) = source {
            if !word.is_empty() {
                self.doc.entries.push(Entry {
                    start: self.doc.text.len(),
                    word: word.into(),
                    source,
                    fixed: false,
                });
            }
        }
        self.doc.text.push_str(text);
    }
    pub fn text(&self) -> &str {
        &self.doc.text
    }
    pub fn operation(&mut self, op: i32, gpu: &Worker, semantic: &Semantic) -> Option<Value> {
        match op {
            0 => self.clear(),
            1 | 2 => {
                self.cancel();
                if !self.enabled || !self.doc.entries.iter().any(|e| eligible(&self.doc, e)) {
                    return Some(json!({"started":false}));
                }
                let (tx, rx) = channel();
                let job = ReviewJob {
                    doc: self.doc.clone(),
                    generation: self.generation.clone(),
                    token: self.generation.load(Ordering::Acquire),
                    deep: op == 2,
                    reply: tx,
                    semantic: semantic.clone(),
                };
                self.pending = Some(rx);
                gpu.review(job);
                return Some(json!({"started":true}));
            }
            3 => {
                let result = match self.pending.as_ref() {
                    Some(rx) => match rx.try_recv() {
                        Ok(x) => x,
                        Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                        Err(_) => Outcome::Unchanged,
                    },
                    None => Outcome::Unchanged,
                };
                self.pending = None;
                let e = match result {
                    Outcome::Veto => return Some(json!({"veto":true})),
                    Outcome::Unchanged => return Some(json!({})),
                    Outcome::Change(e) => e,
                };
                let pos = self.doc.entries[e.index].start;
                let mut replacement = self.doc.text.clone();
                replacement.replace_range(pos..pos + e.before.len(), &e.after);
                let data = json!({"before":self.doc.text,"after":replacement,"automatic":e.automatic,
                    "from":e.before,"to":e.after});
                self.offered = Some(e);
                return Some(data);
            }
            4 | 5 => {
                let undo = op == 5;
                if self.applied != undo {
                    return None;
                }
                let e = self.offered.as_ref()?;
                let entry = self.doc.entries.get_mut(e.index)?;
                let (old, new) = if undo {
                    (&e.after, &e.before)
                } else {
                    (&e.before, &e.after)
                };
                if entry.word != *old {
                    return None;
                }
                self.doc
                    .text
                    .replace_range(entry.start..entry.start + old.len(), new);
                entry.word = new.clone();
                entry.fixed = true;
                self.applied = !undo;
            }
            6 => {
                if let Some(e) = &self.offered {
                    self.doc.entries[e.index].fixed = true;
                }
                self.cancel()
            }
            7 => (),
            8 => self.cancel(),
            9 | 10 => {
                self.clear();
                self.enabled = op == 10;
            }
            _ => return None,
        }
        Some(json!({"before":self.doc.text}))
    }
}
fn is_punct(c: char) -> bool {
    "，。？！；：、".contains(c)
}
fn han(c: char) -> bool {
    matches!(c, '\u{4e00}'..='\u{9fff}')
}
fn eligible(doc: &Document, e: &Entry) -> bool {
    !e.fixed
        && doc.text[e.start + e.word.len()..]
            .chars()
            .filter(|&c| han(c))
            .take(4)
            .count()
            >= 4
}
pub struct ReviewJob {
    doc: Document,
    generation: Arc<AtomicU64>,
    token: u64,
    deep: bool,
    reply: Sender<Outcome>,
    semantic: Semantic,
}
impl ReviewJob {
    pub fn stale(&self) -> bool {
        self.token != self.generation.load(Ordering::Acquire)
    }
    pub fn run(self, model: &mut Scorer, dict: &Dictionary) {
        let mut options = Vec::new();
        for (idx, e) in self.doc.entries.iter().enumerate().rev() {
            if self.stale() {
                return;
            }
            if !eligible(&self.doc, e) {
                continue;
            }
            let tail = &self.doc.text[e.start + e.word.len()..];
            if !self.deep && tail.chars().filter(|c| "。！？".contains(*c)).count() > 2 {
                break;
            }
            if let Some(edit) = self.evaluate(idx, e, tail, model, dict) {
                options.push(edit)
            }
            if !self.deep && tail.chars().count() > 36 {
                break;
            }
        }
        if self.stale() {
            return;
        }
        options.sort_by(|a, b| b.gain.total_cmp(&a.gain));
        if self.deep && !options.is_empty() {
            let tx = self.semantic.tx.clone();
            let _ = tx.send((self, options));
        } else {
            self.finish(options.into_iter().find(|e| e.automatic));
        }
    }

    // Clef never holds up the GPU or the Qwen queue. Even an explicitly
    // allowed cold start runs off the input thread and becomes stale on input.
    fn finish(self, edit: Option<Edit>) {
        if self.stale() {
            return;
        }
        let Some(mut edit) = edit else {
            let _ = self.reply.send(Outcome::Unchanged);
            return;
        };
        let Some(cfg) = Config::read(&self.semantic.config, edit.automatic) else {
            let _ = self.reply.send(Outcome::Change(edit));
            return;
        };
        let fallback = (self.reply.clone(), edit.clone());
        let launch = std::thread::Builder::new()
            .name("Xiaoqiu-Clef".into())
            .spawn(move || {
                let text = &self.doc.text;
                let pos = self.doc.entries[edit.index].start;
                let state = format!("{}…{}", &text[..pos], &text[pos + edit.before.len()..]);
                let active = || {
                    !self.stale()
                        && Config::read(&self.semantic.config, edit.automatic).as_ref()
                            == Some(&cfg)
                };
                let verdict = cfg.decide(&state, &edit.before, &edit.after, || !active());
                if self.stale() {
                    return;
                }
                match verdict.filter(|_| active()) {
                    Some(Verdict::Original) => {
                        let _ = self.reply.send(Outcome::Veto);
                        return;
                    }
                    Some(Verdict::Uncertain) => edit.automatic = false,
                    Some(Verdict::Alternative) => {
                        // A strong vote may promote only dictionary-supported
                        // suggestions with a substantial local likelihood gain.
                        edit.automatic |= edit.lexical
                            && edit.margin >= 1.5
                            && edit.lift >= 2.8
                            && edit.gain >= 2.3;
                    }
                    None => (), // Offline, busy, disabled or timed out: keep the local result.
                }
                let _ = self.reply.send(Outcome::Change(edit));
            });
        if launch.is_err() {
            let _ = fallback.0.send(Outcome::Change(fallback.1));
        }
    }
    fn evaluate(
        &self,
        idx: usize,
        e: &Entry,
        tail: &str,
        model: &mut Scorer,
        dict: &Dictionary,
    ) -> Option<Edit> {
        let split = dict.split(&e.source.raw);
        let units = &split.first()?.units;
        if units.len() != e.word.chars().count() || units.len() > 32 || units.is_empty() {
            return None;
        }
        let left = &self.doc.text[..e.start];
        let right: String = tail.chars().take(if self.deep { 96 } else { 32 }).collect();
        let mut candidates = vec![e.word.clone()];
        let mut lexical = vec![true];
        let mut seen = HashSet::from([e.word.clone()]);
        let mut pool = e.source.choices.clone();
        // Recover readings that missed the original beam. The shortlist and
        // all changed syllables are checked against the actual key sequence.
        for width in [2usize, 3] {
            if width > units.len() {
                continue;
            }
            let prefix = &e.word[..(units.len() - width) * 3];
            for w in dict.view().lookup(
                &units[units.len() - width..],
                if self.deep { 64 } else { 12 },
            ) {
                pool.push(format!("{prefix}{}", w.text));
            }
        }
        for other in pool {
            if other.len() != e.word.len() || !other.chars().all(han) || !seen.insert(other.clone())
            {
                continue;
            }
            let first = e
                .word
                .chars()
                .zip(other.chars())
                .position(|(a, b)| a != b)?;
            let end = units.len()
                - e.word
                    .chars()
                    .rev()
                    .zip(other.chars().rev())
                    .take_while(|(a, b)| a == b)
                    .count();
            if end - first > 3 {
                continue;
            }
            let part = &other[first * 3..end * 3];
            let was = &e.word[first * 3..end * 3];
            if was
                .chars()
                .chain(part.chars())
                .any(|c| "不没无非否他她它你我您零一二三四五六七八九十百千万亿".contains(c))
            {
                continue;
            }
            if !matches(dict, &units[first..end], part) {
                continue;
            }
            // For one character edits require dictionary support for a larger
            // surrounding word before granting automatic replacement.
            let mut supported = end - first > 1;
            if !supported && first > 0 {
                supported = matches(
                    dict,
                    &units[first - 1..end],
                    &other[(first - 1) * 3..end * 3],
                );
            }
            if !supported && end < units.len() {
                supported = matches(
                    dict,
                    &units[first..end + 1],
                    &other[first * 3..(end + 1) * 3],
                );
            }
            candidates.push(other);
            lexical.push(supported);
            if candidates.len() >= if self.deep { 94 } else { 36 } {
                break;
            }
        }
        if candidates.len() < 2 || self.stale() {
            return None;
        }
        let prior = model.score(left, &candidates).ok()?;
        let mut indices = vec![0];
        let mut rest = (1..prior.len())
            .filter(|&i| prior[i] - prior[0] >= -6.5)
            .collect::<Vec<_>>();
        rest.sort_by(|a, b| prior[*b].total_cmp(&prior[*a]));
        indices.extend(rest.into_iter().take(if self.deep { 10 } else { 7 }));
        if indices.len() < 2 || self.stale() {
            return None;
        }
        let texts = indices
            .iter()
            .map(|&i| format!("{}{}", candidates[i], right))
            .collect::<Vec<_>>();
        let joint = model.score(left, &texts).ok()?;
        let mut ordered = (0..joint.len()).collect::<Vec<_>>();
        ordered.sort_by(|&a, &b| joint[b].total_cmp(&joint[a]));
        let top = ordered[0];
        if top == 0 {
            return None;
        }
        let i = indices[top];
        let gain = joint[top] - joint[0];
        let lift = gain - (prior[i] - prior[0]);
        let margin = joint[top] - joint[ordered[1]];
        if !gain.is_finite() || !lift.is_finite() || gain < 1.15 || lift < 1.55 || margin < 0.6 {
            return None;
        }
        let automatic = lexical[i] && gain >= 3.4 && lift >= 3.4 && margin >= 1.55;
        Some(Edit {
            index: idx,
            before: e.word.clone(),
            after: candidates[i].clone(),
            automatic,
            margin,
            lift,
            gain,
            lexical: lexical[i],
        })
    }
}
fn matches(dict: &Dictionary, units: &[Unit], word: &str) -> bool {
    dict.view()
        .lookup(units, 1800)
        .iter()
        .any(|w| w.text == word)
}

// The review worker outlives changes made by the independent settings app.
// Opt in only on a boolean true. The default path never starts Python.
fn qwen_enabled(file: &Path) -> bool {
    if !std::fs::symlink_metadata(file).is_ok_and(|m| m.is_file() && m.len() <= 4096) {
        return false;
    }
    std::fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|v| v["enabled"] == true)
}

// The Qwen3 cross-encoder scores evidence from the entire tracked text. It
// returns two numbers per question, never new text or unconstrained rewrites.
#[derive(Clone)]
pub struct Semantic {
    tx: Sender<(ReviewJob, Vec<Edit>)>,
    config: Arc<PathBuf>,
}
impl Semantic {
    pub fn start(resources: &Path, user: &Path) -> Self {
        let (tx, rx) = channel::<(ReviewJob, Vec<Edit>)>();
        let script = resources.join("rerank.py");
        // Optional local files. Never search the current directory, PATH or a model hub.
        let qwen = user.join("Qwen3");
        let py = qwen.join("venv/bin/python");
        let dir = qwen.join("model");
        let qwen_config = user.join("qwen3.json");
        let _ = std::thread::Builder::new()
            .name("Xiaoqiu-Review".into())
            .spawn(move || {
                for (job, mut edits) in rx {
                    if job.stale() {
                        continue;
                    }
                    edits.truncate(6);
                    let enabled = || qwen_enabled(&qwen_config);
                    let scores = if enabled()
                        && script.is_file()
                        && py.is_file()
                        && dir.join("model.safetensors").is_file()
                    {
                        let pairs = edits
                            .iter()
                            .map(|e| {
                                let doc = &job.doc;
                                let pos = doc.entries[e.index].start;
                                let q = format!(
                                    "{}…{}",
                                    &doc.text[..pos],
                                    &doc.text[pos + e.before.len()..]
                                );
                                json!([q, [e.before, e.after]])
                            })
                            .collect::<Vec<_>>();
                        semantic_scores(&py, &script, &dir, &pairs, || job.stale() || !enabled())
                            .filter(|_| enabled())
                    } else {
                        None
                    };
                    if job.stale() {
                        continue;
                    }
                    if let Some(scores) = scores {
                        let mut kept = Vec::new();
                        for (mut e, [old, new]) in edits.into_iter().zip(scores) {
                            let delta = new - old;
                            if !delta.is_finite() || delta < -0.8 {
                                continue;
                            }
                            e.automatic = e.lexical
                                && e.margin >= 1.5
                                && e.lift >= 2.8
                                && e.gain >= 2.3
                                && delta >= 1.45;
                            e.gain += delta.clamp(-1., 3.) * 0.5;
                            kept.push(e)
                        }
                        edits = kept;
                    } else {
                        for e in &mut edits {
                            e.automatic = false;
                        }
                    }
                    edits.sort_by(|a, b| {
                        b.automatic
                            .cmp(&a.automatic)
                            .then(b.gain.total_cmp(&a.gain))
                    });
                    job.finish(edits.into_iter().next());
                }
            });
        Self {
            tx,
            config: Arc::new(user.join("clef.json")),
        }
    }
}
fn semantic_scores(
    py: &Path,
    script: &Path,
    dir: &Path,
    pairs: &[Value],
    cancelled: impl Fn() -> bool,
) -> Option<Vec<[f32; 2]>> {
    if cancelled() {
        return None;
    }
    let mut child = Command::new(py)
        .args(["-I", "-B"])
        .arg(script)
        .arg(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let wrote = child
        .stdin
        .take()
        .is_some_and(|mut w| writeln!(w, "{}", json!(pairs)).is_ok());
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() && wrote => break,
            Ok(None) if wrote && !cancelled() && start.elapsed() < Duration::from_secs(12) => {
                std::thread::sleep(Duration::from_millis(25))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let raw = BufReader::new(child.stdout.take()?).lines().next()?.ok()?;
    let result: Vec<[f32; 2]> = serde_json::from_str(&raw).ok()?;
    (result.len() == pairs.len()).then_some(result)
}
