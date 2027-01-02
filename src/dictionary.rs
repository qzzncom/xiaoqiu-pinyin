// Both postings lists point to a single copy of each word. Index records are
// sorted by a hash of the reading, then descending frequency. Verify the reading
// on lookup, including abbreviated syllables, so hash collisions are harmless.
use crate::fuzzy;
use memmap2::Mmap;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, BufRead, BufReader, BufWriter, Write},
    path::Path,
    sync::{Arc, OnceLock},
};

fn u32at(d: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(d[i..i + 4].try_into().unwrap())
}
fn hash<'a>(parts: impl Iterator<Item = &'a str>, initials: bool) -> u32 {
    let mut x = if initials {
        192882725u32
    } else {
        2166136261u32
    };
    for s in parts {
        for &b in &s.as_bytes()[..if initials { 1 } else { s.len() }] {
            x = (x ^ b as u32).wrapping_mul(16777619);
        }
        x = x.wrapping_mul(16777619);
    }
    x
}

pub fn build(input: &Path, output: &Path) -> io::Result<()> {
    let mut postings = Vec::new();
    let mut body = Vec::new();
    let mut syllables = HashMap::<String, u16>::new();
    let mut table = Vec::new();
    for line in BufReader::new(File::open(input)?).lines() {
        let line = line?;
        let mut fields = line.split('\t');
        let (Some(py), Some(word), Some(freq)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let f = freq.parse::<u32>().unwrap_or(0);
        let parts = py.split_whitespace().collect::<Vec<_>>();
        if f == 0
            || parts.is_empty()
            || parts.len() > 16
            || word.chars().count() != parts.len()
            || parts
                .iter()
                .any(|s| !s.bytes().all(|c| c.is_ascii_lowercase()))
        {
            continue;
        }
        let offset = u32::try_from(body.len()).unwrap();
        for abbr in [true, false] {
            postings.push((hash(parts.iter().copied(), abbr), Reverse(f), offset));
        }
        body.extend(f.to_le_bytes());
        body.push(parts.len() as u8);
        body.push(word.len() as u8);
        for syl in parts {
            let id = if let Some(&id) = syllables.get(syl) {
                id
            } else {
                let id = u16::try_from(table.len()).unwrap();
                syllables.insert(syl.to_string(), id);
                table.push(syl.to_string());
                id
            };
            body.extend(id.to_le_bytes());
        }
        body.extend(word.as_bytes());
    }
    postings.sort_unstable();
    let tab = table.join(" ");
    let mut w = BufWriter::new(File::create(output)?);
    w.write_all(b"QY01")?;
    w.write_all(&(tab.len() as u32).to_le_bytes())?;
    w.write_all(&(postings.len() as u32).to_le_bytes())?;
    w.write_all(&(body.len() as u32).to_le_bytes())?;
    w.write_all(tab.as_bytes())?;
    eprintln!("{} readings • {} words", table.len(), postings.len() / 2);
    for (k, _, off) in postings {
        w.write_all(&k.to_le_bytes())?;
        w.write_all(&off.to_le_bytes())?;
    }
    w.write_all(&body)?;
    w.flush()
}

pub struct Dictionary {
    overlay: std::sync::RwLock<Option<Overlay>>,
    revision: std::sync::atomic::AtomicU64,
    bytes: Mmap,
    start: usize,
    count: usize,
    body: usize,
    table: Vec<String>,
    exact: HashSet<String>,
    prefixes: HashSet<String>,
    fuzzy: OnceLock<fuzzy::Index>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Unit {
    pub py: String,
    pub end: usize,
    pub short: bool,
    pub(crate) variants: Option<Arc<fuzzy::Variants>>,
}
impl Unit {
    // Zero for an exact reading, otherwise the switches required by this word.
    fn matches(&self, py: &str) -> Option<u8> {
        if self.short {
            return py.starts_with(&self.py).then_some(0);
        }
        if self.py == py {
            return Some(0);
        }
        self.variants
            .as_ref()?
            .iter()
            .find_map(|(alt, bits)| (alt == py).then_some(*bits))
    }
}
#[derive(Clone, Debug)]
pub struct Pathway {
    pub units: Vec<Unit>,
    pub cost: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Word<'a> {
    pub text: &'a str,
    pub freq: u32,
    pub(crate) required: u8,
}
impl Word<'_> {
    pub(crate) fn weight(&self) -> f32 {
        self.freq as f32 / (1u32 << (2 * self.required.count_ones())) as f32
    }
}
impl Dictionary {
    pub fn load(path: &Path) -> io::Result<Self> {
        // The signed app bundle is immutable while a copy is in use.
        let bytes = unsafe { Mmap::map(&File::open(path)?)? };
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "词典数据错误");
        if bytes.len() < 16 || &bytes[..4] != b"QY01" {
            return Err(bad());
        }
        let start = 16 + u32at(&bytes, 4) as usize;
        let count = u32at(&bytes, 8) as usize;
        let body = start + count * 8;
        if body + u32at(&bytes, 12) as usize != bytes.len() {
            return Err(bad());
        }
        let table: Vec<String> = std::str::from_utf8(&bytes[16..start])
            .map_err(|_| bad())?
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let exact = table.iter().cloned().collect();
        let mut prefixes = HashSet::new();
        for s in &table {
            for i in 1..s.len() {
                prefixes.insert(s[..i].to_string());
            }
        }
        Ok(Self {
            overlay: Default::default(),
            revision: Default::default(),
            bytes,
            start,
            count,
            body,
            table,
            exact,
            prefixes,
            fuzzy: OnceLock::new(),
        })
    }
    pub fn len(&self) -> usize {
        self.count / 2
    }
    /// Full syllables represented by the bundled dictionary, without fuzzy matches.
    pub fn syllables(&self) -> impl Iterator<Item = Unit> + '_ {
        self.table.iter().map(|py| Unit {
            py: py.clone(),
            end: py.len(),
            short: false,
            variants: None,
        })
    }

    pub fn lookup(&self, units: &[Unit], limit: usize) -> Vec<Word<'_>> {
        // All supported changes preserve the first letter. For a span with
        // multiple fuzzy syllables, scan one initials bucket and validate
        // each reading, never the Cartesian product of its alternatives.
        let fuzzy = units.iter().any(|u| u.variants.is_some());
        let short = fuzzy || units.iter().any(|u| u.short);
        let key = hash(units.iter().map(|u| u.py.as_str()), short);
        let data = &*self.bytes;
        let (mut l, mut r) = (0, self.count);
        while l < r {
            let m = (l + r) / 2;
            if u32at(data, self.start + 8 * m) < key {
                l = m + 1
            } else {
                r = m
            }
        }
        let mut result = Vec::with_capacity(limit.min(32));
        for i in l..self.count {
            let p = self.start + 8 * i;
            if u32at(data, p) != key {
                break;
            }
            let entry = self.body + u32at(data, p + 4) as usize;
            let len = data[entry + 4] as usize;
            if len != units.len() {
                continue;
            }
            let mut required = 0;
            if !units.iter().enumerate().all(|(j, u)| {
                let t = entry + 6 + 2 * j;
                let s = &self.table[u16::from_le_bytes([data[t], data[t + 1]]) as usize];
                let Some(bits) = u.matches(s) else {
                    return false;
                };
                required |= bits;
                true
            }) {
                continue;
            }
            let at = entry + 6 + 2 * len;
            if let Ok(text) = std::str::from_utf8(&data[at..at + data[entry + 5] as usize]) {
                result.push(Word {
                    text,
                    freq: u32at(data, entry),
                    required,
                });
                if !fuzzy && result.len() >= limit {
                    break;
                }
            }
        }
        if fuzzy {
            result.sort_by(|a, b| b.weight().total_cmp(&a.weight()));
            result.truncate(limit);
        }
        result
    }

    // Shortest reading paths with hard boundaries at apostrophes. Keep close
    // alternatives so a phrase like 'fangan' can be read as fang an or fan gan.
    pub fn split(&self, raw: &str) -> Vec<Pathway> {
        self.split_fuzzy(raw, 0)
    }
    pub(crate) fn split_fuzzy(&self, raw: &str, mask: u8) -> Vec<Pathway> {
        if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_lowercase() || b == 39) {
            return vec![];
        }
        let n = raw.len();
        let variants = (mask != 0).then(|| self.fuzzy.get_or_init(|| fuzzy::index(&self.table)));
        // In a long initial-only run, "zh" can stand for two words
        // (zhen hao). Still allow zh/ch/sh inside a mixed spelling.
        let initials = n >= 3 && !raw.contains(['a', 'e', 'i', 'o', 'u', 'v']);
        let mut dp = vec![Vec::<Pathway>::new(); n + 1];
        dp[0].push(Pathway {
            units: vec![],
            cost: 0.,
        });
        for i in 0..n {
            if dp[i].is_empty() {
                continue;
            }
            let mut prev = std::mem::take(&mut dp[i]);
            prev.sort_by(|a, b| a.cost.total_cmp(&b.cost));
            prev.truncate(4);
            if raw.as_bytes()[i] == 39 {
                dp[i + 1].extend(prev);
                continue;
            }
            for j in i + 1..=n.min(i + 7) {
                let part = &raw[i..j];
                if part.ends_with('\'') {
                    break;
                }
                if initials && part.len() > 1 {
                    continue;
                }
                let exact =
                    self.exact.contains(part) && (part != "ng" || raw == "ng") && part != "hm";
                let full = exact
                    || variants.and_then(|v| v.get(part)).is_some_and(|entries| {
                        entries.iter().any(|(_, bits)| bits & mask == *bits)
                    });
                let short = self.prefixes.contains(part)
                    && (j == n || part.len() == 1 || matches!(part, "zh" | "ch" | "sh"));
                if !(full || short) {
                    continue;
                }
                let penalty = if full {
                    if part == "a" || part == "e" || part == "o" {
                        1.8
                    } else {
                        1.25
                    }
                } else if j == n && part.len() > 1 {
                    2.45
                } else if part.len() == 2 {
                    3.25
                } else {
                    4.0
                };
                for path in &prev {
                    let mut x = path.clone();
                    x.cost += penalty;
                    x.units.push(Unit {
                        py: part.to_owned(),
                        end: j,
                        short: !full,
                        variants: None,
                    });
                    dp[j].push(x);
                }
            }
        }
        let mut paths = dp.pop().unwrap();
        paths.retain(|p| !p.units.is_empty());
        paths.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        paths.truncate(4);
        if let Some(best) = paths.first().map(|p| p.cost) {
            paths.retain(|p| p.cost <= best + 2.9);
        }
        if let Some(index) = variants {
            for unit in paths
                .iter_mut()
                .flat_map(|p| &mut p.units)
                .filter(|u| !u.short)
            {
                unit.variants = fuzzy::variants(index, &unit.py, mask);
            }
        }
        paths
    }
}

// User dictionaries have a separate index. Both the raw key and its initials
// reference a single variable-length record. Unlike the system dictionary,
// shortcuts can have arbitrary text, including non-Chinese characters.
fn key_hash(bytes: impl Iterator<Item = u8>) -> u32 {
    bytes.fold(2166136261, |h, b| (h ^ u32::from(b)).wrapping_mul(16777619))
}

fn letters(py: &str) -> impl Iterator<Item = u8> + '_ {
    py.bytes().filter(u8::is_ascii_lowercase)
}
fn initials(py: &str) -> impl Iterator<Item = u8> + '_ {
    py.split_whitespace().map(|p| p.as_bytes()[0])
}

/// Compile validated readings into a new staging file. Publish by rename only;
/// a live input method may still have the previous inode mapped.
pub fn build_overlay(input: &Path, output: &Path) -> io::Result<()> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "词库索引输入错误或超出大小限制");
    let mut records = Vec::new();
    let mut postings = Vec::new();
    for line in BufReader::new(File::open(input)?).lines() {
        let line = line?;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split('\t');
        let py = fields.next().ok_or_else(bad)?.replace('\'', " ");
        let word = fields.next().ok_or_else(bad)?;
        let freq = fields
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or_else(bad)?;
        let kind = match fields.next() {
            Some("personal") => 0u8,
            Some("extra") => 1u8,
            _ => return Err(bad()),
        };
        if fields.next().is_some()
            || py.len() > 256
            || !py.bytes().all(|b| b.is_ascii_lowercase() || b == b' ')
            || !(1..=128).contains(&letters(&py).count())
            || word.is_empty()
            || word.chars().count() > 48
            || word.chars().any(char::is_control)
            || !(1..=10_000_000).contains(&freq)
        {
            return Err(bad());
        }
        let off = u32::try_from(records.len()).map_err(|_| bad())?;
        records.push(kind);
        records.extend(freq.to_le_bytes());
        records.extend((py.len() as u16).to_le_bytes());
        records.push(word.len() as u8);
        records.extend(py.as_bytes());
        records.extend(word.as_bytes());
        postings.push((key_hash(letters(&py)), kind * 2, Reverse(freq), off));
        if initials(&py).count() > 1 && !initials(&py).eq(letters(&py)) {
            postings.push((key_hash(initials(&py)), kind * 2 + 1, Reverse(freq), off));
        }
    }
    postings.sort_unstable();
    let count = u32::try_from(postings.len()).map_err(|_| bad())?;
    let size = u32::try_from(records.len()).map_err(|_| bad())?;
    let mut w = BufWriter::new(File::create(output)?);
    w.write_all(b"XQL1")?;
    w.write_all(&count.to_le_bytes())?;
    w.write_all(&size.to_le_bytes())?;
    for (key, _, _, off) in postings {
        w.write_all(&key.to_le_bytes())?;
        w.write_all(&off.to_le_bytes())?;
    }
    w.write_all(&records)?;
    w.flush()
}

struct Overlay {
    data: Mmap,
    count: usize,
    body: usize,
    personal: bool,
}

struct Record<'a> {
    py: &'a str,
    personal: bool,
    word: Word<'a>,
}

impl Overlay {
    fn load(path: &Path, personal: bool) -> Option<Self> {
        let f = File::open(path).ok()?;
        if !f.metadata().ok()?.is_file() {
            return None;
        }
        // SAFETY: only lexicon.bin is mapped. The manager publishes immutable
        // snapshots by atomic rename. Editable TSV files are never mapped.
        let data = unsafe { Mmap::map(&f) }.ok()?;
        if data.len() < 12 || &data[..4] != b"XQL1" {
            return None;
        }
        let count = u32at(&data, 4) as usize;
        let body = 12 + count * 8;
        if body + u32at(&data, 8) as usize != data.len() {
            return None;
        }
        Some(Self {
            data,
            count,
            body,
            personal,
        })
    }

    // Validate offsets and strings lazily. Loading an index never reads all
    // records into RAM, even for dictionaries containing millions of words.
    fn record(&self, offset: usize) -> Option<Record<'_>> {
        let b = self.data.get(self.body + offset..)?;
        if b.len() < 8 || b[0] > 1 || (b[0] == 0 && !self.personal) {
            return None;
        }
        let freq = u32at(b, 1);
        let pos = 8 + u16::from_le_bytes([b[5], b[6]]) as usize;
        if pos > 264 || b[7] == 0 || !(1..=10_000_000).contains(&freq) {
            return None;
        }
        let py = std::str::from_utf8(b.get(8..pos)?).ok()?;
        let text = std::str::from_utf8(b.get(pos..pos + b[7] as usize)?).ok()?;
        if text.chars().any(char::is_control) || text.chars().count() > 48 {
            return None;
        }
        Some(Record {
            py,
            personal: b[0] == 0,
            word: Word {
                text,
                freq,
                required: 0,
            },
        })
    }

    fn find(&self, key: u32) -> impl Iterator<Item = Record<'_>> {
        let posting = |i| 12 + i * 8;
        let (mut lo, mut hi) = (0, self.count);
        while lo < hi {
            let m = (lo + hi) / 2;
            if u32at(&self.data, posting(m)) < key {
                lo = m + 1
            } else {
                hi = m
            }
        }
        (lo..self.count)
            .map(posting)
            .take_while(move |&p| u32at(&self.data, p) == key)
            .filter_map(|p| self.record(u32at(&self.data, p + 4) as usize))
    }
}

pub struct DictionaryView<'a> {
    dict: &'a Dictionary,
    overlay: std::sync::RwLockReadGuard<'a, Option<Overlay>>,
}

impl Dictionary {
    pub fn install_overlay(&self, file: &Path, personal: bool) -> bool {
        let map = Overlay::load(file, personal);
        let loaded = map.is_some();
        *self.overlay.write().unwrap() = map;
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::Release);
        loaded
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn view(&self) -> DictionaryView<'_> {
        DictionaryView {
            dict: self,
            overlay: self.overlay.read().unwrap(),
        }
    }

    pub fn shortcuts(&self, raw: &str) -> (Vec<String>, Vec<String>) {
        let (mut personal, mut extra) = (vec![], vec![]);
        if let Some(map) = &*self.overlay.read().unwrap() {
            for r in map.find(key_hash(letters(raw))) {
                let exact = letters(r.py).eq(letters(raw));
                if !exact && !initials(r.py).eq(letters(raw)) {
                    continue;
                }
                // Apostrophes are optional but must coincide with syllable
                // boundaries. For instance "woxi'an" matches "wo xi an".
                if exact && raw.contains('\'') && r.py.contains(' ') {
                    let mut typed = raw.bytes().peekable();
                    if !r.py.split_whitespace().all(|part| {
                        typed.next_if_eq(&b'\'');
                        part.bytes().all(|b| typed.next() == Some(b))
                    }) || typed.next().is_some()
                    {
                        continue;
                    }
                }
                let list = if r.personal {
                    &mut personal
                } else {
                    &mut extra
                };
                if !list.iter().any(|s| s == r.word.text) {
                    list.push(r.word.text.to_owned());
                }
                if list.len() >= 12 {
                    break;
                }
            }
        }
        (personal, extra)
    }
}

impl DictionaryView<'_> {
    pub fn lookup(&self, units: &[Unit], limit: usize) -> Vec<Word<'_>> {
        // Single-syllable user entries have a full spelling index only.
        // Use those same small buckets for the system dictionary too.
        if let [unit] = units {
            if let Some(variants) = &unit.variants {
                let mut exact = unit.clone();
                exact.variants = None;
                let mut words = self.lookup(std::slice::from_ref(&exact), limit);
                for (py, bits) in variants.iter() {
                    exact.py.clone_from(py);
                    let mut other = self.lookup(std::slice::from_ref(&exact), limit);
                    for w in &mut other {
                        w.required = *bits;
                    }
                    words.extend(other);
                }
                words.sort_by(|a, b| b.weight().total_cmp(&a.weight()));
                words.truncate(limit);
                return words;
            }
        }
        let mut result = self.dict.lookup(units, limit);
        let Some(index) = &*self.overlay else {
            return result;
        };
        let fuzzy = units.iter().any(|u| u.variants.is_some());
        let short = fuzzy || units.iter().any(|u| u.short);
        let key = if short {
            key_hash(units.iter().filter_map(|u| u.py.bytes().next()))
        } else {
            key_hash(units.iter().flat_map(|u| u.py.bytes()))
        };
        let mut matches = 0;
        for entry in index.find(key) {
            let mut parts = entry.py.split_whitespace();
            let mut required = 0;
            if !units.iter().all(|u| {
                let Some(bits) = parts.next().and_then(|py| u.matches(py)) else {
                    return false;
                };
                required |= bits;
                true
            }) || parts.next().is_some()
                || entry.word.text.chars().count() != units.len()
            {
                continue;
            }
            let w = Word {
                required,
                ..entry.word
            };
            if let Some(i) = result.iter().position(|base| base.text == w.text) {
                if result[i].weight() >= w.weight() {
                    continue;
                }
                result.remove(i);
            }
            let position = result.partition_point(|c| c.weight() >= w.weight());
            if position < limit {
                result.insert(position, w);
                result.truncate(limit);
            }
            matches += 1;
            if !fuzzy && matches >= limit {
                break;
            }
        }
        result
    }
}
