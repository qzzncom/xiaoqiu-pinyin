use crate::{
    decoder::{decode_fuzzy, Choice, Decode},
    dictionary::Dictionary,
    personal::Personal,
    review::{Review, Semantic, Source},
    scheduler::{Job, Prediction, Worker},
    writing::{CompositionModel, WritingModels},
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering::*},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
const COLUMNS: usize = 5;
const GRID_SIZE: usize = COLUMNS * 5;
pub const HISTORY_CHARS: usize = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CandidateMode {
    Compact,
    PickRow,
    PickColumn,
}

impl CandidateMode {
    fn page_size(self) -> usize {
        if self == Self::Compact {
            COLUMNS
        } else {
            GRID_SIZE
        }
    }
}

pub struct Runtime {
    pub dict: Arc<Dictionary>,
    pub ane: Worker,
    pub gpu: Worker,
    personal: Mutex<Personal>,
    semantic: Semantic,
}
impl Runtime {
    pub fn new(root: &Path, user: &Path) -> Result<Arc<Self>, String> {
        let dict = Arc::new(Dictionary::load(&root.join("dict.bin")).map_err(|e| e.to_string())?);
        let models = root.join("model");
        let writing = Arc::new(WritingModels::new(user));
        Ok(Arc::new(Self {
            ane: Worker::start(false, &models, dict.clone(), writing.clone()),
            gpu: Worker::start(true, &models, dict.clone(), writing),
            dict,
            semantic: Semantic::start(root, user),
            personal: Mutex::new(Personal::new(user)),
        }))
    }
    pub fn status(&self) -> String {
        format!(
            "本地词库 {} 万 · ANE {} · GPU {}",
            self.dict.len() / 10000,
            self.ane.label(),
            self.gpu.label()
        )
    }
}

// A single short-lived commit, matched by the host against the exact text
// still present in the editing client. No document text crosses the FFI.
struct RecentWord {
    token: u64,
    raw: String,
    text: String,
    fuzzy: u8,
    generation: u64,
    at: Instant,
    explicit: Option<u8>,
    deleting: bool,
}

pub struct Session {
    rt: Arc<Runtime>,
    version: Arc<AtomicU64>,
    writing: Option<CompositionModel>,
    tx: Sender<Prediction>,
    rx: Receiver<Prediction>,
    raw: String,
    cursor: usize,
    ascii: bool,
    fuzzy: u8,
    history: String,
    prev: Instant,
    d: Decode,
    learning: bool,
    generation: u64,
    token: u64,
    recent: Option<RecentWord>,
    hints: Vec<String>,
    pinned: Vec<String>,
    imported: Vec<String>,
    pred: Vec<(String, f32)>,
    rescored: Vec<(String, f32)>,
    menu: Vec<Choice>,
    focus: usize,
    mode: CandidateMode,
    locked: bool,
    quote: bool,
    squote: bool,
    review: Review,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl Session {
    pub fn new(rt: Arc<Runtime>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            rt,
            version: Arc::new(AtomicU64::new(0)),
            writing: None,
            tx,
            rx,
            raw: String::new(),
            cursor: 0,
            ascii: false,
            fuzzy: 0,
            history: String::new(),
            prev: Instant::now(),
            d: Decode::default(),
            learning: true,
            generation: 0,
            token: 0,
            recent: None,
            hints: vec![],
            pinned: vec![],
            imported: vec![],
            pred: vec![],
            rescored: vec![],
            menu: vec![],
            focus: 0,
            mode: CandidateMode::Compact,
            locked: false,
            quote: false,
            squote: false,
            review: Review::default(),
        }
    }
    pub fn set_fuzzy(&mut self, mask: u32) {
        // Keep both the preedit and any expanded grid stable until the next
        // composition. Swift refreshes the preference before the first key.
        if self.raw.is_empty() {
            self.fuzzy = mask as u8;
        }
    }
    pub fn set_learning(&mut self, enabled: bool) {
        if self.learning != enabled {
            self.learning = enabled;
            self.recent = None;
        }
    }

    // A manually selected word might itself be used only to extract a
    // character. Don't promote the source word when it was immediately edited.
    fn settle_choice(&mut self) {
        if let Some(word) = self.recent.take() {
            if let Some(bits) = word.explicit.filter(|_| !word.deleting && self.learning) {
                self.rt.personal.lock().unwrap().choose(
                    &word.raw,
                    &word.text,
                    bits,
                    word.generation,
                    false,
                );
            }
        }
    }

    pub fn finish_learning(&mut self, token: u64) {
        if self.recent.as_ref().is_some_and(|word| word.token == token) {
            self.settle_choice();
        }
    }

    pub fn learn_retained(&mut self, token: u64, start: usize, len: usize) -> bool {
        if !self.learning || !self.recent.as_ref().is_some_and(|w| w.token == token) {
            return false;
        }
        let word = self.recent.take().unwrap();
        let count = word.text.chars().count();
        if !word.deleting
            || word.at.elapsed() > Duration::from_secs(7)
            || len == 0
            || len >= count
            || (start != 0 && start != count - len)
        {
            return false;
        }
        // The primary split can be wrong (e.g. xi'an vs xian). Match the
        // exact committed word in its original lattice before slicing.
        let paths = self.rt.dict.split_fuzzy(&word.raw, word.fuzzy);
        let view = self.rt.dict.view();
        let Some((units, required)) =
            paths
                .iter()
                .filter(|p| p.units.len() == count)
                .find_map(|p| {
                    view.lookup(&p.units, 100)
                        .into_iter()
                        .find(|w| w.text == word.text)
                        .map(|w| (&p.units, w.required))
                })
        else {
            return false;
        };
        let kept = word.text.chars().skip(start).take(len).collect::<String>();
        let slice = &units[start..start + len];
        // Preserve any explicitly typed syllable separator inside the result.
        let key = &word.raw[slice[0].end - slice[0].py.len()..slice[len - 1].end];
        let bits = if required == 0 {
            0
        } else {
            view.lookup(slice, 256)
                .into_iter()
                .find(|w| w.text == kept && w.required & required == w.required)
                .map_or(required, |w| w.required)
        };
        drop(view);
        self.rt
            .personal
            .lock()
            .unwrap()
            .choose(key, &kept, bits, word.generation, true)
    }

    fn cancel(&self) {
        self.version.fetch_add(1, AcqRel);
    }
    fn update(&mut self, new: bool) {
        self.cancel();
        self.locked = false;
        self.focus = 0;
        self.mode = CandidateMode::Compact;
        self.pred.clear();
        self.rescored.clear();
        self.menu.clear();
        if self.raw.is_empty() {
            self.writing = None;
            self.d = Decode::default();
            self.pinned.clear();
            self.hints.clear();
            self.imported.clear();
            return;
        }
        {
            let mut personal = self.rt.personal.lock().unwrap();
            let matches = personal.get(&self.raw, new, &self.rt.dict, self.fuzzy, self.learning);
            if new {
                self.writing = None;
                self.generation = personal.generation();
            }
            self.pinned = matches.pinned;
            self.imported = matches.extra;
            self.hints = matches.hints;
        }
        self.d = decode_fuzzy(&self.rt.dict, &self.raw, self.fuzzy);
        self.merge();
        let n = self.d.units.len();
        if n == 0 || n > 32 || (n == 1 && self.history.is_empty()) {
            return;
        }
        let abbreviated = self.d.units.iter().filter(|u| u.short).count();
        let job = Arc::new(Job {
            writing: self.writing.get_or_insert_with(Default::default).clone(),
            version: self.version.load(Acquire),
            active: self.version.clone(),
            ctx: self.history.clone(),
            units: self.d.units.clone(),
            pool: self
                .d
                .full
                .iter()
                .filter(|c| c.text.chars().count() == n)
                .take((160 / n).clamp(5, 32))
                .cloned()
                .collect(),
            reply: self.tx.clone(),
        });
        self.rt.ane.send(job.clone());
        if (n >= 4 || abbreviated >= 3) && job.pool.len() > 1 {
            self.rt.gpu.send(job);
        }
    }
    pub fn poll(&mut self) -> Option<Value> {
        let mut changed = false;
        for msg in self.rx.try_iter() {
            if self.locked || msg.version != self.version.load(Acquire) || self.raw.is_empty() {
                continue;
            }
            if msg.gpu {
                self.rescored = msg.scores;
            } else {
                self.pred = msg.scores;
            }
            changed = true;
        }
        if !changed {
            return None;
        }
        self.merge();
        Some(self.output(true, ""))
    }
    fn merge(&mut self) {
        let mut all = Vec::new();
        let n = self.d.units.len();
        let mut unique = HashSet::new();
        let mut put = |c: Choice| {
            if unique.insert((c.text.clone(), c.end)) {
                all.push(c)
            }
        };
        for t in &self.pinned {
            put(Choice::new(t.clone(), self.raw.len(), 100.));
        }
        let mut ranked: Vec<Choice> = vec![];
        if n >= 3 || !self.history.is_empty() {
            let prior = self
                .d
                .full
                .iter()
                .enumerate()
                .map(|(i, c)| (c.text.as_str(), i))
                .collect::<HashMap<_, _>>();
            for (text, score) in self.pred.iter().chain(&self.rescored) {
                if !score.is_finite() {
                    continue;
                }
                let bonus = match prior.get(text.as_str()) {
                    Some(0) => 2.3,
                    Some(1..=4) => 1.2,
                    Some(_) => 0.5,
                    None => 0.,
                };
                ranked.push(Choice::new(text.clone(), self.raw.len(), score + bonus));
            }
            ranked.sort_by(|a, b| b.score.total_cmp(&a.score));
            let mut words = HashSet::new();
            ranked.retain(|c| words.insert(c.text.clone()));
        }
        if ranked.is_empty() {
            ranked.extend(self.d.full.iter().take(4).cloned());
        }
        // For a single syllable keep the exact winner, while making a fuzzy
        // reading accessible even when the exact spelling has hundreds of hits.
        if n == 1 && self.d.units[0].variants.is_some() {
            for fuzzy in [false, true] {
                if let Some(c) = self
                    .d
                    .full
                    .iter()
                    .find(|c| (c.required != 0) == fuzzy && c.text.chars().count() == 1)
                {
                    put(c.clone());
                }
            }
        }
        // Protect an exact multi-syllable dictionary term (e.g. a technical
        // name) from a rewrite to unrelated, individually common characters.
        if n >= 3 && self.d.units.iter().all(|u| !u.short) {
            if let Some(w) = self.rt.dict.view().lookup(&self.d.units, 1).first() {
                if w.required == 0
                    && w.freq >= 200
                    && self.d.full.first().is_some_and(|c| c.text == w.text)
                {
                    put(Choice::new(w.text.to_owned(), self.raw.len(), 0.));
                }
            }
        }
        let is_short = n >= 3 && self.d.units.iter().any(|u| u.short);
        // Keep the normal winner, reserving space on page one for exact
        // imported readings and initials even after asynchronous reranking.
        if !self.imported.is_empty() {
            if let Some(best) = ranked.first() {
                put(best.clone());
            }
            for word in self.imported.iter().take(2) {
                put(Choice::new(word.clone(), self.raw.len(), 0.));
            }
        }
        for c in ranked.iter().take(if is_short { 3 } else { 2 }) {
            put(c.clone())
        }
        if !is_short {
            if let Some(first) = self.d.full.first() {
                put(first.clone())
            }
        }
        if n >= 2 {
            // Always offer a dictionary word and a first syllable for manual corrections.
            if let Some(w) = self.d.partial.iter().find(|x| x.text.chars().count() > 1) {
                put(w.clone())
            }
            if let Some(w) = self.d.partial.iter().find(|x| x.text.chars().count() == 1) {
                put(w.clone())
            }
        }
        for word in self.imported.iter().skip(2) {
            put(Choice::new(word.clone(), self.raw.len(), 0.));
        }
        for k in 0..100 {
            if k < 12 {
                if let Some(c) = ranked.get(k) {
                    put(c.clone());
                }
            }
            if let Some(c) = self.d.full.get(k) {
                put(c.clone())
            }
            if let Some(c) = self.d.partial.get(k) {
                put(c.clone())
            }
        }
        // One observation can surface a missing word without replacing the
        // default winner, manual priorities, or a more recent explicit choice.
        let after = self.pinned.len().max(1);
        for hint in self.hints.iter().rev() {
            if let Some(pos) = all
                .iter()
                .position(|c| &c.text == hint && c.end == self.raw.len())
            {
                if pos < after {
                    continue;
                }
                all.remove(pos);
            }
            all.insert(
                after.min(all.len()),
                Choice::new(hint.clone(), self.raw.len(), 0.),
            );
        }
        self.menu = all;
        self.focus = self.focus.min(self.menu.len().saturating_sub(1));
    }
    fn output(&self, handled: bool, commit: &str) -> Value {
        let size = self.mode.page_size();
        let start = self.focus / size * size;
        let items = self
            .menu
            .iter()
            .skip(start)
            .take(size)
            .map(|x| &x.text)
            .collect::<Vec<_>>();
        let mut pre = String::new();
        let mut caret = self.cursor;
        let mut boundaries = self.d.units.iter().map(|u| u.end).peekable();
        for (i, ch) in self.raw.char_indices() {
            if boundaries.peek() == Some(&i) {
                boundaries.next();
                if ch != '\'' {
                    pre.push(' ');
                    if self.cursor >= i {
                        caret += 1;
                    }
                }
            }
            pre.push(ch);
        }
        json!({"handled":handled,"raw":self.raw,"commit":commit,"preedit":pre,"caret":caret,
               "page":start/size,"prev":start>0,"next":start+size<self.menu.len(),"items":items,
               "expanded":self.mode!=CandidateMode::Compact,
               "choosingColumn":self.mode==CandidateMode::PickColumn,
               "highlight":self.focus-start,"ascii":self.ascii})
    }
    fn remember(&mut self, t: &str) {
        let mut v: Vec<char> = self
            .history
            .chars()
            .chain(t.chars())
            .rev()
            .take(HISTORY_CHARS)
            .collect();
        v.reverse();
        self.history = v.into_iter().collect();
    }
    fn clear(&mut self) {
        self.raw.clear();
        self.cursor = 0;
        self.update(false)
    }
    fn finish(&mut self) -> String {
        if self.raw.is_empty() {
            return String::new();
        }
        let mut result = self.raw.clone();
        if let Some(c) = self.menu.get(self.focus) {
            result = c.text.clone();
            if c.end < self.raw.len() {
                let remain = self.raw[c.end..].trim_start_matches('\'');
                let d = decode_fuzzy(&self.rt.dict, remain, self.fuzzy);
                result.push_str(d.full.first().map(|x| x.text.as_str()).unwrap_or(remain));
            }
        }
        self.clear();
        self.remember(&result);
        result
    }
    fn pick(&mut self, index: usize, explicit: bool) -> Value {
        if self.menu.is_empty() {
            let t = self.finish();
            return self.output(true, &t);
        }
        let Some(c) = self.menu.get(index).cloned() else {
            return self.output(true, "");
        };
        let explicit = if self.learning && explicit && (index != 0 || c.end < self.raw.len()) {
            // Neural reranking may have replaced a dictionary Choice. Recover
            // its reading before learning, so disabling a pair disables its
            // learned shortcuts too. Unknown model paths stay in this mode.
            let required = if self.fuzzy == 0 {
                0
            } else {
                self.d
                    .full
                    .iter()
                    .chain(&self.d.partial)
                    .find(|w| w.text == c.text && w.end == c.end)
                    .map_or(self.fuzzy, |w| w.required)
            };
            Some(required)
        } else {
            None
        };
        let watch = self.learning
            && c.end == self.raw.len()
            && (2..=3).contains(&c.text.chars().count())
            && c.text.chars().all(
                |ch| matches!(ch as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0x20000..=0x323af),
            );
        if watch {
            self.token = self.token.wrapping_add(1);
            self.recent = Some(RecentWord {
                token: self.token,
                raw: self.raw.clone(),
                text: c.text.clone(),
                fuzzy: self.fuzzy,
                generation: self.generation,
                at: Instant::now(),
                explicit,
                deleting: false,
            });
        } else if let Some(required) = explicit {
            self.rt.personal.lock().unwrap().choose(
                &self.raw[..c.end],
                &c.text,
                required,
                self.generation,
                false,
            );
        }
        self.remember(&c.text);
        self.raw = self.raw[c.end..].trim_start_matches('\'').to_owned();
        self.cursor = self.raw.len();
        self.update(false);
        let mut result = self.output(true, &c.text);
        if watch {
            result["learningToken"] = json!(self.token);
        }
        result
    }
    pub fn select(&mut self, slot: usize) -> Value {
        self.review.cancel();
        let out = self.select_inner(slot);
        if let Some(s) = out["commit"].as_str() {
            self.review.commit(s, None);
        }
        out
    }
    fn select_inner(&mut self, slot: usize) -> Value {
        // Mouse slots are relative to the entire visible panel, even while
        // the keyboard is waiting for a row number.
        let size = self.mode.page_size();
        if slot >= size || self.raw.is_empty() {
            return self.output(false, "");
        }
        self.pick(self.focus / size * size + slot, true)
    }
    fn digit(&mut self, slot: usize) -> Value {
        match self.mode {
            CandidateMode::Compact => self.select_inner(slot),
            CandidateMode::PickRow => {
                let row = self.focus / GRID_SIZE * GRID_SIZE + slot * COLUMNS;
                if row < self.menu.len() {
                    self.focus = row;
                    self.mode = CandidateMode::PickColumn;
                }
                self.output(true, "")
            }
            CandidateMode::PickColumn => self.pick(self.focus / COLUMNS * COLUMNS + slot, true),
        }
    }
    fn navigate(&mut self, code: i32) -> Value {
        // Freeze the visible order until composition changes. A late model
        // result must not move the word between the two numeric keystrokes.
        self.locked = true;
        self.cancel();
        let last = self.menu.len().saturating_sub(1);
        let size = self.mode.page_size();
        let expanded = self.mode != CandidateMode::Compact;
        let row = self.focus / COLUMNS * COLUMNS;
        match code {
            125 if !expanded && self.menu.len() > COLUMNS => {
                self.mode = CandidateMode::PickRow;
            }
            125 if expanded => {
                if row + COLUMNS <= last {
                    self.focus = (self.focus + COLUMNS).min(last);
                }
            }
            126 if expanded => {
                if row == 0 {
                    self.mode = CandidateMode::Compact;
                } else {
                    self.focus -= COLUMNS;
                }
            }
            123 | 124 if expanded => {
                self.mode = CandidateMode::PickColumn;
                self.focus = if code == 123 {
                    self.focus.saturating_sub(1).max(row)
                } else {
                    (self.focus + 1).min(row + COLUMNS - 1).min(last)
                };
            }
            126 => self.focus = self.focus.saturating_sub(1),
            125 | 48 => self.focus = if self.focus < last { self.focus + 1 } else { 0 },
            116 | 27 | 121 | 24 => {
                let page = self.focus / size;
                let target = if matches!(code, 116 | 27) {
                    page.saturating_sub(1)
                } else {
                    (page + 1).min(last / size)
                };
                if !expanded || target != page {
                    self.focus = target * size;
                    if expanded {
                        self.mode = CandidateMode::PickRow;
                    }
                }
            }
            _ => unreachable!(),
        }
        self.output(true, "")
    }
    pub fn reset(&mut self, commit: bool) -> Value {
        self.settle_choice();
        self.review.clear();
        let text = if commit {
            self.finish()
        } else {
            self.clear();
            String::new()
        };
        self.history.clear();
        self.quote = false;
        self.squote = false;
        self.output(true, &text)
    }
    pub fn review(&mut self, op: i32) -> Option<Value> {
        if matches!(op, 1..=5) && !self.raw.is_empty() {
            return None;
        }
        let result = self.review.operation(op, &self.rt.gpu, &self.rt.semantic)?;
        if matches!(op, 4 | 5) {
            self.recent = None;
            self.history.clear();
            let t = self.review.text().to_owned();
            self.remember(&t);
        }
        if matches!(op, 0 | 9 | 10) {
            self.history.clear()
        }
        Some(result)
    }
    pub fn key(&mut self, code: i32, text: &str, flags: u32) -> Value {
        if let Some(word) = self.recent.as_mut() {
            if matches!(code, 51 | 117 | 123 | 124)
                && flags & !1 == 0
                && word.at.elapsed() < Duration::from_secs(5)
            {
                word.deleting |= matches!(code, 51 | 117);
            } else {
                self.settle_choice();
            }
        }
        if self.prev.elapsed() > Duration::from_secs(100) {
            self.review.clear()
        }
        self.review.cancel();
        let normal = code == 49 || matches!(text, "," | "." | "!" | "?" | ";" | ":");
        let source = if self.review.enabled
            && normal
            && !self.raw.is_empty()
            && !self.locked
            && self.focus == 0
            && self.pinned.is_empty()
            && self.menu.first().is_some_and(|e| e.end == self.raw.len())
        {
            Some(Source {
                raw: self.raw.clone(),
                choices: self
                    .menu
                    .iter()
                    .filter(|e| e.end == self.raw.len())
                    .take(28)
                    .map(|e| e.text.clone())
                    .collect(),
            })
        } else {
            None
        };
        let out = self.key_inner(code, text, flags);
        if code == 1000 || !out["handled"].as_bool().unwrap_or(false) || matches!(code, 36 | 76) {
            self.review.clear();
        } else if let Some(s) = out["commit"].as_str() {
            self.review.commit(s, source);
        }
        out
    }
    fn key_inner(&mut self, code: i32, text: &str, flags: u32) -> Value {
        if self.prev.elapsed() > Duration::from_secs(100) {
            self.history.clear();
        }
        self.prev = Instant::now();
        if code == 1000 {
            self.ascii = !self.ascii;
            let t = self.raw.clone();
            self.clear();
            self.history.clear();
            return self.output(true, &t);
        }
        if self.ascii || flags & 30 != 0 {
            return self.output(false, "");
        }
        let active = !self.raw.is_empty();
        let ch = text.chars().next().unwrap_or('\0');
        if active {
            match code {
                53 if self.mode != CandidateMode::Compact => {
                    self.mode = CandidateMode::Compact;
                    return self.output(true, "");
                }
                53 => {
                    self.clear();
                    return self.output(true, "");
                }
                36 | 76 => {
                    let t = self.raw.clone();
                    self.clear();
                    self.history.clear();
                    return self.output(true, &t);
                }
                49 => return self.pick(self.focus, self.locked),
                51 | 117 => {
                    if code == 51 && self.cursor > 0 {
                        self.cursor -= 1;
                        self.raw.remove(self.cursor);
                    } else if code == 117 && self.cursor < self.raw.len() {
                        self.raw.remove(self.cursor);
                    }
                    self.update(false);
                    return self.output(true, "");
                }
                123 | 124 if self.mode != CandidateMode::Compact && flags & 1 == 0 => {
                    return self.navigate(code);
                }
                123 | 124 | 115 | 119 => {
                    self.cursor = match code {
                        123 => self.cursor.saturating_sub(1),
                        124 => (self.cursor + 1).min(self.raw.len()),
                        115 => 0,
                        _ => self.raw.len(),
                    };
                    return self.output(true, "");
                }
                126 | 125 | 48 | 116 | 121 | 27 | 24 if flags & 1 == 0 => {
                    return self.navigate(code);
                }
                _ => {}
            }
            if ('1'..='5').contains(&ch) {
                return self.digit(ch as usize - '1' as usize);
            }
            if self.mode != CandidateMode::Compact && ch.is_ascii_digit() {
                return self.output(true, "");
            }
            if ch == '\'' {
                if self.cursor > 0
                    && !self.raw[..self.cursor].ends_with('\'')
                    && self.raw.len() < 128
                {
                    self.raw.insert(self.cursor, ch);
                    self.cursor += 1;
                    self.update(false);
                }
                return self.output(true, "");
            }
        }
        if ch.is_ascii_lowercase() && flags & 1 == 0 {
            if self.raw.len() >= 128 {
                return self.output(true, "");
            }
            self.raw.insert(self.cursor, ch);
            self.cursor += 1;
            self.update(!active);
            return self.output(true, "");
        }
        if ch.is_ascii_uppercase() {
            if !active {
                return self.output(false, "");
            }
            let mut t = self.raw.clone();
            t.push(ch);
            self.clear();
            self.history.clear();
            return self.output(true, &t);
        }
        let punct = match ch {
            ',' => "，",
            '.' => "。",
            '!' => "！",
            '?' => "？",
            ';' => "；",
            ':' => "：",
            '(' => "（",
            ')' => "）",
            '[' => "【",
            ']' => "】",
            '<' => "《",
            '>' => "》",
            '\\' => "、",
            '^' => "……",
            '_' => "——",
            '"' => {
                self.quote = !self.quote;
                if self.quote {
                    "“"
                } else {
                    "”"
                }
            }
            '\'' => {
                self.squote = !self.squote;
                if self.squote {
                    "‘"
                } else {
                    "’"
                }
            }
            _ => "",
        };
        if !punct.is_empty() {
            let mut t = self.finish();
            t.push_str(punct);
            self.remember(punct);
            return self.output(true, &t);
        }
        if active && ch.is_ascii_graphic() {
            let mut t = self.finish();
            t.push(ch);
            return self.output(true, &t);
        }
        if !active && matches!(code, 51 | 117 | 36 | 123..=126) {
            self.history.clear();
        }
        self.output(false, "")
    }
}
