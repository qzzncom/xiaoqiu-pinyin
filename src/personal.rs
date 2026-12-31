// Store only explicit selections and the verified retained portion of a word.
// Never persist surrounding text, raw events or the discarded characters.
use crate::dictionary::Dictionary;
use std::{
    cmp::Reverse,
    collections::HashMap,
    fs::{self, OpenOptions},
    hash::{Hash, Hasher},
    io::{BufRead, BufReader, Write},
    os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::mpsc::{channel, Receiver, Sender},
    time::SystemTime,
};
#[derive(Clone, Debug)]
struct Selection {
    word: String,
    required: u8,
    // Zero is an explicit choice. A single inferred choice is a weaker hint.
    learned: u16,
}
type Entries = HashMap<String, Vec<Selection>>;

pub struct Matches {
    pub pinned: Vec<String>,
    pub extra: Vec<String>,
    pub hints: Vec<String>,
}

fn epoch(lock: &Path) -> u64 {
    fs::metadata(lock).map_or(0, |m| m.len())
}

fn open_lock(path: &Path) -> std::io::Result<fs::File> {
    let f = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    f.lock()?;
    Ok(f)
}

fn save(history: &Path, lock: &Path, generation: u64, map: Entries) -> std::io::Result<()> {
    // Serialize with LearningHistory.clear in both macOS applications.
    let guard = open_lock(lock)?;
    if guard.metadata()?.len() != generation {
        return Ok(());
    }
    let tmp = history.with_extension("tmp");
    let mut dst = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    let mut lines = String::new();
    for (key, values) in map {
        for Selection {
            word,
            required,
            learned,
        } in values
        {
            lines.push_str(&format!("{key}\t{word}"));
            if required != 0 {
                lines.push_str(&format!("\tfuzzy={required}"));
            }
            if learned != 0 {
                lines.push_str(&format!("\tlearn={learned}"));
            }
            lines.push('\n');
        }
    }
    dst.write_all(lines.as_bytes())?;
    fs::rename(&tmp, history)
}
type Stamp = (SystemTime, u64, u64);
fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.ino(), metadata.len()))
}
pub struct Personal {
    file: PathBuf,
    index: PathBuf,
    versions: (Option<Stamp>, Option<Stamp>),
    pending: Option<Receiver<Option<Manual>>>,
    custom: Option<Manual>,
    picked: Entries,
    lock: PathBuf,
    generation: u64,
    tx: Sender<(u64, Entries)>,
}

// Only reached when a legacy TSV is present or the user edits it by hand.
// Keep compact offsets instead of a second in-memory copy of every word. The
// user may edit/truncate this file, so read_at is safer than mapping its bytes.
struct Manual {
    file: fs::File,
    offsets: Vec<(u32, Reverse<u32>, u64)>,
}

fn fingerprint(key: &str) -> u32 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut h);
    h.finish() as u32
}

fn fields(line: &str) -> Option<(String, &str, u32)> {
    let mut items = line.trim_start_matches('\u{feff}').split('\t');
    let key = items.next()?.replace(' ', "").to_ascii_lowercase();
    let phrase = items.next()?.trim();
    if key.is_empty()
        || key.len() > 128
        || !key.bytes().all(|b| b.is_ascii_lowercase() || b == 39)
        || phrase.is_empty()
        || phrase.chars().count() > 48
        || phrase.chars().any(char::is_control)
    {
        return None;
    }
    Some((
        key,
        phrase,
        items
            .next()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(1000),
    ))
}

impl Manual {
    fn load(path: &Path) -> Option<Self> {
        let mut reader = BufReader::new(fs::File::open(path).ok()?);
        let mut offsets = Vec::new();
        let mut pos = 0u64;
        let mut line = String::new();
        loop {
            line.clear();
            let n = reader.read_line(&mut line).ok()?;
            if n == 0 {
                break;
            }
            if let Some((key, _, freq)) = fields(&line) {
                offsets.push((fingerprint(&key), Reverse(freq), pos));
            }
            pos += n as u64;
        }
        offsets.sort_unstable();
        Some(Self {
            file: reader.into_inner(),
            offsets,
        })
    }

    fn lookup(&self, raw: &str) -> Vec<String> {
        let target = fingerprint(raw);
        let start = self.offsets.partition_point(|(h, _, _)| *h < target);
        let mut buf = [0u8; 512];
        let mut hits = Vec::new();
        for &(h, _, offset) in &self.offsets[start..] {
            if h != target || hits.len() == 12 {
                break;
            }
            let Ok(n) = self.file.read_at(&mut buf, offset) else {
                continue;
            };
            let len = buf[..n].iter().position(|&b| b == b'\n').unwrap_or(n);
            if len == buf.len() {
                continue;
            }
            let Some((key, text, _)) = std::str::from_utf8(&buf[..len]).ok().and_then(fields)
            else {
                continue;
            };
            if key != raw {
                continue;
            }
            hits.push(text.to_owned());
        }
        hits
    }
}

fn read_history(path: &Path) -> Entries {
    let mut map = Entries::new();
    if let Ok(file) = fs::File::open(path) {
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            if let Some((key, word, _)) = fields(&line) {
                // Older, two-column selections are always exact.
                let required = line
                    .split('\t')
                    .nth(2)
                    .and_then(|tag| tag.strip_prefix("fuzzy="))
                    .and_then(|bits| bits.parse::<u8>().ok())
                    .unwrap_or(0);
                let learned = line
                    .split('\t')
                    .skip(2)
                    .find_map(|tag| tag.strip_prefix("learn=")?.parse::<u16>().ok())
                    .unwrap_or(0);
                map.entry(key).or_default().push(Selection {
                    word: word.to_owned(),
                    required,
                    learned,
                });
            }
        }
    }
    map
}
impl Personal {
    pub fn new(dir: &Path) -> Self {
        let _ = fs::create_dir_all(dir);
        let file = dir.join("phrases.tsv");
        let history = dir.join("selected.tsv");
        let index = dir.join("lexicon.bin");
        if !index.exists() {
            if let Ok(mut f) = OpenOptions::new()
                .mode(0o600)
                .write(true)
                .create_new(true)
                .open(&file)
            {
                let _=f.write_all("# 一行一个短语，拼音和结果之间按 Tab 键，保存后下次开始输入时生效。\n# 示例去掉开头的 # 即可使用\n#xqpysrf\t小秋拼音输入法\n".as_bytes());
            }
        }
        let lock = dir.join(".learning.lock");
        let guard = open_lock(&lock).ok();
        let generation = epoch(&lock);
        let picked = read_history(&history);
        drop(guard);
        let (tx, rx) = channel::<(u64, Entries)>();
        let writer_lock = lock.clone();
        std::thread::spawn(move || {
            while let Ok(mut snapshot) = rx.recv() {
                for recent in rx.try_iter() {
                    snapshot = recent;
                }
                if let Err(e) = save(&history, &writer_lock, snapshot.0, snapshot.1) {
                    eprintln!("小秋无法保存选词记录: {e}");
                }
            }
        });
        Self {
            file,
            index,
            versions: (None, None),
            pending: None,
            custom: None,
            picked,
            lock,
            generation,
            tx,
        }
    }
    // Refresh only between compositions. The manager atomically publishes the
    // index last. A more recent hand-edited TSV supersedes just the personal rows.
    pub fn get(
        &mut self,
        raw: &str,
        new: bool,
        dict: &Dictionary,
        mask: u8,
        learning: bool,
    ) -> Matches {
        if new {
            self.sync_clear();
            let versions = (stamp(&self.file), stamp(&self.index));
            if versions != self.versions {
                let current = versions.0.map(|s| s.0) <= versions.1.map(|s| s.0);
                let loaded = dict.install_overlay(&self.index, current);
                self.pending = None;
                self.custom = None;
                if !current || !loaded {
                    if versions.0.is_some_and(|meta| meta.2 > 256 * 1024) {
                        let (tx, rx) = channel();
                        let file = self.file.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(Manual::load(&file));
                        });
                        self.pending = Some(rx);
                    } else {
                        self.custom = Manual::load(&self.file);
                    }
                }
                self.versions = versions;
            }
            if let Some(entries) = self.pending.as_ref().and_then(|rx| rx.try_recv().ok()) {
                self.custom = entries;
                self.pending = None;
            }
        }
        let (mut pinned, extra) = dict.shortcuts(raw);
        if let Some(custom) = &self.custom {
            pinned.extend(custom.lookup(raw));
        }
        let mut hints = Vec::new();
        if let Some(words) = self.picked.get(raw).filter(|_| learning) {
            for entry in words
                .iter()
                .filter(|e| e.required & mask == e.required)
                .take(12)
            {
                if entry.learned == 1 {
                    hints.push(entry.word.clone());
                } else {
                    pinned.push(entry.word.clone());
                }
            }
        }
        pinned.truncate(12);
        Matches {
            pinned,
            extra,
            hints,
        }
    }

    fn sync_clear(&mut self) {
        let generation = epoch(&self.lock);
        if generation != self.generation {
            self.picked.clear();
            self.generation = generation;
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn choose(
        &mut self,
        key: &str,
        value: &str,
        required: u8,
        generation: u64,
        inferred: bool,
    ) -> bool {
        self.sync_clear();
        if generation != self.generation
            || key.len() > 64
            || value.chars().count() > 16
            || key.is_empty()
        {
            return false;
        }
        let words = self.picked.entry(key.into()).or_default();
        let mut learned = 0;
        if inferred {
            learned = 1;
            if let Some(previous) = words.iter().find(|w| w.word == value) {
                if previous.learned == 0 {
                    return false;
                }
                if previous.required == required {
                    learned = previous.learned.saturating_add(1);
                }
            }
        }
        words.retain(|w| w.word != value);
        let at = if inferred {
            words.iter().take_while(|w| w.learned == 0).count()
        } else {
            0
        };
        if at >= 4 {
            return false;
        }
        words.insert(
            at,
            Selection {
                word: value.to_owned(),
                required,
                learned,
            },
        );
        words.truncate(4);
        if self.picked.len() > 4096 {
            if let Some(k) = self.picked.keys().find(|k| k.as_str() != key).cloned() {
                self.picked.remove(&k);
            }
        }
        self.tx.send((self.generation, self.picked.clone())).is_ok()
    }
}
