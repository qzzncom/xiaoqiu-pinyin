// All mutable state is under the user's Xiaoqiu directory. Only this short-lived
// utility reads full import tables. The IMK process maps the compiled index.
use super::{
    formats::{normalize, Row},
    json, Result, Value,
};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, BufWriter, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

const HEADER: &str = "# Xiaoqiu ";
pub struct Group {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub rows: Vec<Row>,
    pub path: PathBuf,
    notes: Vec<String>,
    count: usize,
}

fn nonce() -> String {
    format!(
        "{:x}-{:x}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        std::process::id()
    )
}
fn temporary(path: &Path) -> Result<(PathBuf, File)> {
    let tmp = path.with_file_name(format!(".xq-{}.tmp", nonce()));
    let f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    Ok((tmp, f))
}

fn key(py: &str) -> String {
    py.replace(' ', "")
}
pub fn same(a: &Row, b: &Row) -> bool {
    a.word == b.word && key(&a.py) == key(&b.py)
}

// Use the same 418 spellings as our base dictionary (see Lexicon-NOTICE.txt).
// Unseparated abbreviations and user shortcuts must survive verbatim.
pub(super) fn syllables(py: &str, n: usize) -> String {
    if n < 2 || py.len() <= n || py.len() > n * 7 || !py.bytes().all(|b| b.is_ascii_lowercase()) {
        return py.into();
    }
    static TABLE: OnceLock<HashSet<&str>> = OnceLock::new();
    let words = TABLE.get_or_init(|| include_str!("syllables.txt").split_whitespace().collect());
    let mut prev = vec![vec![0u8; py.len() + 1]; n + 1];
    prev[0][0] = 1;
    for j in 1..=n {
        for end in j..=py.len() - (n - j) {
            for at in end.saturating_sub(7)..end {
                if prev[j - 1][at] != 0 && words.contains(&py[at..end]) {
                    prev[j][end] = (end - at) as u8;
                    break;
                }
            }
        }
    }
    let mut end = py.len();
    if prev[n][end] == 0 {
        return py.into();
    }
    let mut split = Vec::with_capacity(n);
    for j in (1..=n).rev() {
        let start = end - prev[j][end] as usize;
        split.push(&py[start..end]);
        end = start;
    }
    split.reverse();
    split.join(" ")
}

impl Group {
    pub fn new(dir: &Path, name: &str) -> Self {
        let id = format!("g{}", nonce());
        Self {
            path: dir.join("Lexicons").join(format!("{id}.tsv")),
            id,
            name: name.to_owned(),
            enabled: true,
            count: 0,
            rows: vec![],
            notes: vec![],
        }
    }
    pub fn info(&self) -> Value {
        json!({"id":self.id,"name":self.name,"enabled":self.enabled,"count":self.count})
    }
    fn builtin(&self) -> bool {
        matches!(self.id.as_str(), "personal" | "selected")
    }
    pub fn load(&mut self) -> Result<()> {
        let data = match fs::read_to_string(&self.path) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && self.builtin() => String::new(),
            Err(e) => return Err(e.into()),
        };
        self.rows.clear();
        self.notes.clear();
        let mut prior = String::new();
        let mut rank = 0;
        for (i, line) in data.trim_start_matches('\u{feff}').lines().enumerate() {
            if !self.builtin() && i == 0 && line.starts_with(HEADER) {
                continue;
            }
            let mut fields = line.split('\t');
            let py = fields.next().unwrap_or("");
            let word = fields.next().unwrap_or("");
            let mut freq = fields.next().and_then(|v| v.parse().ok()).unwrap_or(1000);
            if self.id == "selected" {
                if prior != py {
                    prior = py.into();
                    rank = 0
                }
                freq = 1000u32.saturating_sub(rank).max(1);
                rank += 1;
            }
            if let Ok(row) = normalize(py, word, freq) {
                self.rows.push(row)
            } else if self.id == "personal" {
                // Preserve existing comments and unrecognized hand-edited lines.
                self.notes.push(line.into());
            } else if !self.builtin() && !line.is_empty() {
                return Err(format!(
                    "词库「{}」第 {} 行无法读取，未写入任何改动。",
                    self.name,
                    i + 1
                )
                .into());
            }
        }
        self.count = self.rows.len();
        Ok(())
    }
    fn write(&self, file: File, export: bool) -> Result<()> {
        let mut file = BufWriter::new(file);
        if export {
            writeln!(file, "# 小秋拼音输入法 · 拼音\t词条\t词频")?;
        } else if self.builtin() {
            for line in &self.notes {
                writeln!(file, "{line}")?;
            }
        } else {
            writeln!(
                file,
                "{HEADER}{}",
                json!({"name":self.name,"enabled":self.enabled,"count":self.rows.len()})
            )?;
        }
        for row in &self.rows {
            writeln!(file, "{}\t{}\t{}", row.py, row.word, row.freq)?;
        }
        file.flush()?;
        file.get_ref().sync_all()?;
        Ok(())
    }
    pub fn export(&self, root: &Path, target: &Path) -> Result<()> {
        let folder = target.parent().ok_or("请选择导出位置")?.canonicalize()?;
        let root = root.canonicalize()?;
        if folder.starts_with(root.join("Lexicons"))
            || (folder == root
                && matches!(
                    target
                        .file_name()
                        .and_then(|s| s.to_str())
                        .map(str::to_ascii_lowercase)
                        .as_deref(),
                    Some(
                        "selected.tsv"
                            | ".learning.lock"
                            | "selected.tmp"
                            | "phrases.tsv"
                            | "lexicon.bin"
                            | "phrases.previous.tsv"
                            | ".lexicon.lock"
                            | "qwen3.json"
                            | "clef.json"
                    )
                ))
        {
            return Err("请导出到其他位置，避免覆盖小秋的工作文件。".into());
        }
        let (tmp, f) = temporary(target)?;
        let result = self
            .write(f, true)
            .and_then(|_| Ok(fs::rename(&tmp, target)?));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}

pub fn groups(dir: &Path) -> Result<Vec<Group>> {
    let mut groups = vec![];
    for (id, file, name) in [
        ("personal", "phrases.tsv", "个人词库"),
        ("selected", "selected.tsv", "选词记录"),
    ] {
        let path = dir.join(file);
        let count = match File::open(&path) {
            Ok(f) => BufReader::new(f).lines().try_fold(0usize, |n, l| {
                l.map(|s| n + usize::from(!s.starts_with('#') && s.contains('\t')))
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
            Err(e) => return Err(e.into()),
        };
        groups.push(Group {
            id: id.into(),
            name: name.into(),
            path,
            enabled: true,
            count,
            rows: vec![],
            notes: vec![],
        });
    }
    for ent in fs::read_dir(dir.join("Lexicons"))? {
        let ent = ent?;
        let path = ent.path();
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !id.starts_with('g')
            || path.extension().and_then(|s| s.to_str()) != Some("tsv")
            || !ent.file_type()?.is_file()
        {
            continue;
        }
        let mut header = String::new();
        BufReader::new(File::open(&path)?).read_line(&mut header)?;
        let Some(raw) = header.strip_prefix(HEADER) else {
            continue;
        };
        let meta: Value = serde_json::from_str(raw)?;
        groups.push(Group {
            id: id.into(),
            name: meta["name"].as_str().ok_or("词库名称无效")?.into(),
            enabled: meta["enabled"].as_bool().ok_or("词库开关无效")?,
            count: meta["count"].as_u64().ok_or("词库条目数无效")? as usize,
            rows: vec![],
            notes: vec![],
            path,
        });
    }
    groups[2..].sort_by(|a, b| a.name.cmp(&b.name));
    Ok(groups)
}

// Only private files owned by a single invocation are removed on errors.
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn publish(root: &Path, groups: &mut [Group], change: usize, remove: bool) -> Result<()> {
    let dir = root.join(format!(".build-{}", nonce()));
    fs::create_dir(&dir)?;
    let _cleanup = Scratch(dir.clone());
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    let target = groups[change].path.clone();
    let staged = dir.join("source.tsv");
    if !remove {
        groups[change].write(File::create(&staged)?, false)?;
    }
    let flat = dir.join("enabled.tsv");
    let mut input = BufWriter::new(File::create(&flat)?);
    for (i, g) in groups.iter_mut().enumerate() {
        if !g.enabled || g.id == "selected" || (remove && i == change) {
            continue;
        }
        if i != change {
            g.load()?;
        }
        let kind = if g.id == "personal" {
            "personal"
        } else {
            "extra"
        };
        for r in &g.rows {
            let py = syllables(&r.py, r.word.chars().count());
            writeln!(input, "{py}\t{}\t{}\t{kind}", r.word, r.freq)?;
        }
        if i != change {
            g.rows = vec![];
        }
    }
    input.flush()?;
    drop(input);
    let bin = dir.join("index");
    xiaoqiu::dictionary::build_overlay(&flat, &bin)?;
    for f in [&staged, &bin] {
        if f.exists() {
            fs::set_permissions(f, fs::Permissions::from_mode(0o600))?;
        }
    }
    File::open(&bin)?.sync_all()?;
    // Build to completion before publishing. Keep the previous source for
    // rollback if the second rename fails. Never truncate a mapped index.
    let prior = dir.join("prior");
    let existed = target.try_exists()?;
    if existed {
        fs::copy(&target, &prior)?;
    }
    if groups[change].id == "personal" && existed {
        let back = dir.join("backup");
        fs::copy(&prior, &back)?;
        fs::set_permissions(&back, fs::Permissions::from_mode(0o600))?;
        fs::rename(back, root.join("phrases.previous.tsv"))?;
    }
    if remove {
        fs::remove_file(&target)?;
    } else {
        fs::rename(staged, &target)?;
    }
    if let Err(e) = fs::rename(bin, root.join("lexicon.bin")) {
        if existed {
            fs::rename(prior, target)?;
        } else {
            fs::remove_file(target)?;
        }
        return Err(e.into());
    }
    Ok(())
}
