//! Character-level language-model scoring for the Nova v1 Core ML export.
//! Each worker owns one model session, KV cache and prefix tree. The immutable
//! vocabulary and output projection are shared by the two workers.
use memmap2::Mmap;
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr, CString};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, OnceLock, Weak};

const DIM: usize = 768;
const CAP: usize = 256;
const LARGE: usize = 64;
const SMALL: usize = 24;
const NO_PARENT: usize = usize::MAX;
const OOV: f32 = -30.0;
const MASKED: u16 = 0xf0e2; // -10000.0, IEEE 754 binary16

unsafe extern "C" {
    fn xq_model_open(path: *const c_char, gpu: bool, err: *mut c_char, cap: usize) -> *mut c_void;
    fn xq_model_close(handle: *mut c_void);
    fn xq_model_predict(
        handle: *mut c_void,
        offset: usize,
        count: usize,
        width: usize,
        tokens: *const i32,
        positions: *const i32,
        mask: *const u16,
        hidden: *mut f32,
        lse: *mut f32,
        err: *mut c_char,
        cap: usize,
    ) -> bool;
}

#[link(name = "Accelerate", kind = "framework")]
unsafe extern "C" {
    fn vDSP_dotpr(a: *const f32, da: isize, b: *const f32, db: isize, out: *mut f32, n: usize);
}

struct Vocabulary {
    ids: HashMap<char, u16>,
    start: u16,
    unk: u16,
    data: Mmap,
    matrix_offset: usize,
    rows: Vec<OnceLock<Box<[f32; DIM]>>>,
    lut: Vec<f32>,
}

fn half_float(x: u16) -> f32 {
    let sign = ((x & 0x8000) as u32) << 16;
    let exponent = (x >> 10) & 31;
    let fraction = (x & 1023) as u32;
    if exponent == 0 {
        let unsigned = (fraction as f32) * (1.0 / 16_777_216.0);
        return if sign == 0 { unsigned } else { -unsigned };
    }
    let biased = if exponent == 31 {
        255
    } else {
        exponent as u32 + 112
    };
    f32::from_bits(sign | biased << 23 | fraction << 13)
}

impl Vocabulary {
    fn shared(file: PathBuf) -> Result<Arc<Self>, String> {
        // The second worker usually starts while the first one is loading.
        static LAST: Mutex<Option<(PathBuf, Weak<Vocabulary>)>> = Mutex::new(None);
        let mut memo = LAST.lock().map_err(|_| "vocabulary lock unavailable")?;
        if let Some((path, weak)) = &*memo {
            if *path == file {
                if let Some(v) = weak.upgrade() {
                    return Ok(v);
                }
            }
        }
        let input = File::open(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        // SAFETY: the model is a read-only app resource. Upgrades replace the
        // bundle as a whole and never truncate or write to a mapped file.
        let data = unsafe { Mmap::map(&input) }.map_err(|e| format!("{}: {e}", file.display()))?;
        let value = Arc::new(Self::parse(data).ok_or("invalid Nova v1 vocabulary or weights")?);
        *memo = Some((file, Arc::downgrade(&value)));
        Ok(value)
    }

    fn parse(data: Mmap) -> Option<Self> {
        let field = |at| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        if data.get(..4)? != b"NVAN"
            || field(4)? != 1
            || field(8)? != 12
            || field(12)? != DIM as u32
            || field(16)? != 12
            || field(20)? != 21128
        {
            return None;
        }
        let count = field(20)? as usize;
        let mut ids = HashMap::with_capacity(count);
        let (mut start, mut unk) = (None, None);
        let mut p = 56;
        for i in 0..count as u16 {
            let len = u16::from_le_bytes(data.get(p..p + 2)?.try_into().ok()?) as usize;
            p += 2;
            match std::str::from_utf8(data.get(p..p + len)?).ok()? {
                "[CLS]" => start = Some(i),
                "[UNK]" => unk = Some(i),
                word => {
                    let mut chars = word.chars();
                    if let (Some(ch), None) = (chars.next(), chars.next()) {
                        ids.insert(ch, i);
                    }
                }
            }
            p += len;
        }
        // Check the entire matrix up front, without reading the optional
        // segmentation and entity heads or expanding 21,128 rows at startup.
        data.get(p..p + count * DIM * 2)?;
        Some(Self {
            ids,
            start: start?,
            unk: unk?,
            data,
            matrix_offset: p,
            rows: (0..count).map(|_| OnceLock::new()).collect(),
            lut: (0..=u16::MAX).map(half_float).collect(),
        })
    }

    // Both workers use exactly the same FP32 values and dot product as before.
    // The first use of a character initializes its row once across both threads.
    fn row(&self, token: u16) -> &[f32; DIM] {
        let i = usize::from(token);
        self.rows[i].get_or_init(|| {
            let start = self.matrix_offset + i * DIM * 2;
            let packed = &self.data[start..start + DIM * 2];
            let mut row = Box::new([0.; DIM]);
            for (value, b) in row.iter_mut().zip(packed.chunks_exact(2)) {
                *value = self.lut[u16::from_le_bytes([b[0], b[1]]) as usize];
            }
            row
        })
    }

    fn token(&self, ch: char) -> u16 {
        self.ids.get(&ch).copied().unwrap_or(self.unk)
    }
}

struct Node {
    parent: usize,
    token: u16,
    position: i32,
}

// An edge (parent, next token) can be scored without running its last token
// through the network. This matters for lists of single-character candidates.
struct Query {
    end: usize,
    edges: Vec<(usize, u16)>,
}

pub struct Scorer {
    session: NonNull<c_void>,
    gpu: bool,
    vocab: Arc<Vocabulary>,
    context: Vec<u16>,
    trie: HashMap<(usize, u16), usize>,
    nodes: Vec<Node>,
    computed: usize,
    hidden: Vec<[f32; DIM]>,
    lse: Vec<f32>,
    mask: Vec<u16>,
}

impl Drop for Scorer {
    fn drop(&mut self) {
        // SAFETY: the pointer comes from xq_model_open and is uniquely owned.
        unsafe { xq_model_close(self.session.as_ptr()) }
    }
}

impl Scorer {
    pub fn load(dir: &Path, gpu: bool) -> Result<Self, String> {
        let vocab = Vocabulary::shared(dir.join("gpt2_ane_aux.bin"))?;
        let path = dir.join("gpt2_ane.mlmodelc");
        let name = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
        let mut err = [0 as c_char; 512];
        // SAFETY: both strings live through the call. The bridge only writes
        // up to err.len() bytes including its trailing NUL.
        let ptr = unsafe { xq_model_open(name.as_ptr(), gpu, err.as_mut_ptr(), err.len()) };
        let session = NonNull::new(ptr).ok_or_else(|| error_message(&err))?;
        let mut scorer = Self {
            session,
            gpu,
            vocab,
            context: Vec::new(),
            trie: HashMap::with_capacity(CAP),
            nodes: Vec::with_capacity(CAP),
            computed: 0,
            hidden: vec![[0.; DIM]; CAP],
            lse: vec![0.; CAP],
            mask: vec![MASKED; LARGE * (CAP + LARGE)],
        };
        // Core ML can defer GPU pipeline compilation until the first call.
        // Do that on our loading worker, before it advertises readiness.
        scorer.append(NO_PARENT, scorer.vocab.start);
        scorer.context.push(scorer.vocab.start);
        scorer.flush()?;
        Ok(scorer)
    }

    /// Sum log p(character | history) without an EOS or length adjustment.
    pub fn score(&mut self, context: &str, texts: &[String]) -> Result<Vec<f32>, String> {
        let mut out = Vec::with_capacity(texts.len());
        self.evaluate(context, texts, false, |s, q| {
            out.push(
                q.edges
                    .iter()
                    .map(|&(node, id)| s.logp(node, id))
                    .sum::<f32>(),
            );
        })?;
        Ok(out)
    }

    /// For each prefix, return log probabilities in the supplied character order.
    pub fn next(
        &mut self,
        context: &str,
        prefixes: &[String],
        chars: &[char],
    ) -> Result<Vec<Vec<f32>>, String> {
        let ids: Vec<_> = chars.iter().map(|&ch| self.vocab.token(ch)).collect();
        let mut out = Vec::with_capacity(prefixes.len());
        self.evaluate(context, prefixes, true, |s, q| {
            out.push(ids.iter().map(|&id| s.logp(q.end, id)).collect());
        })?;
        Ok(out)
    }

    fn evaluate(
        &mut self,
        context: &str,
        texts: &[String],
        include_last: bool,
        mut emit: impl FnMut(&Self, &Query),
    ) -> Result<(), String> {
        if texts.is_empty() {
            return Ok(());
        }
        let mut sequence: Vec<_> = context
            .chars()
            .rev()
            .take(32)
            .map(|c| self.vocab.token(c))
            .collect();
        sequence.push(self.vocab.start);
        sequence.reverse();
        if self.context != sequence {
            self.trie.clear();
            self.nodes.clear();
            self.computed = 0;
            let mut last = NO_PARENT;
            for &token in &sequence {
                last = self.append(last, token);
            }
            self.context = sequence;
        }
        let root = self.context.len() - 1;
        let mut pending = Vec::new();
        for text in texts {
            let tokens: Vec<_> = text.chars().map(|c| self.vocab.token(c)).collect();
            let steps = if include_last {
                tokens.len()
            } else {
                tokens.len().saturating_sub(1)
            };
            if self.context.len() + steps > CAP {
                return Err("language model candidate exceeds the context capacity".into());
            }
            if self.nodes.len() + steps > CAP {
                let mut cursor = root;
                let mut matched = 0;
                for &token in &tokens[..steps] {
                    let Some(&next) = self.trie.get(&(cursor, token)) else {
                        break;
                    };
                    cursor = next;
                    matched += 1;
                }
                if self.nodes.len() + (steps - matched) > CAP {
                    self.flush()?;
                    for q in pending.drain(..) {
                        emit(self, &q);
                    }
                    // Retain the committed context and its corresponding KV rows.
                    self.trie.clear();
                    self.nodes.truncate(self.context.len());
                    self.computed = self.nodes.len();
                }
            }
            let mut node = root;
            let mut edges = Vec::new();
            for (i, &id) in tokens.iter().enumerate() {
                if !include_last {
                    edges.push((node, id));
                }
                if i < steps {
                    node = self.append(node, id);
                }
            }
            pending.push(Query { end: node, edges });
        }
        self.flush()?;
        for q in &pending {
            emit(self, q);
        }
        Ok(())
    }

    fn append(&mut self, parent: usize, token: u16) -> usize {
        if let Some(&i) = self.trie.get(&(parent, token)) {
            return i;
        }
        let id = self.nodes.len();
        let position = if parent == NO_PARENT {
            0
        } else {
            self.nodes[parent].position + 1
        };
        self.nodes.push(Node {
            parent,
            token,
            position,
        });
        self.trie.insert((parent, token), id);
        id
    }

    fn flush(&mut self) -> Result<(), String> {
        while self.computed < self.nodes.len() {
            let offset = self.computed;
            // A normal ANE search step has at most 22 branches. Keep one
            // specialization per worker. Split longer prefix rebuilds across
            // windows, carrying their KV rows forward without pruning paths.
            let width = if self.gpu { LARGE } else { SMALL };
            let n = (self.nodes.len() - offset).min(width);
            let cols = CAP + width;
            let mut tokens = [0_i32; LARGE];
            let mut positions = [0_i32; LARGE];
            let mask = &mut self.mask[..width * cols];
            mask.fill(MASKED);
            for (i, row) in mask.chunks_exact_mut(cols).enumerate() {
                // Only this node and its ancestors are visible. The first 256
                // columns are cached rows. The rest are this prediction's rows.
                row[CAP + i] = 0;
                if i >= n {
                    continue;
                }
                let node = &self.nodes[offset + i];
                tokens[i] = i32::from(node.token);
                positions[i] = node.position;
                let mut parent = node.parent;
                while parent != NO_PARENT {
                    let slot = if parent < offset {
                        parent
                    } else {
                        CAP + (parent - offset)
                    };
                    row[slot] = 0;
                    parent = self.nodes[parent].parent;
                }
            }
            let mut err = [0 as c_char; 512];
            // SAFETY: the tree is capped at CAP, output rows [offset, offset+n)
            // are contiguous, and the three input slices match the chosen width.
            let ok = unsafe {
                xq_model_predict(
                    self.session.as_ptr(),
                    offset,
                    n,
                    width,
                    tokens.as_ptr(),
                    positions.as_ptr(),
                    mask.as_ptr(),
                    self.hidden[offset..].as_mut_ptr().cast(),
                    self.lse[offset..].as_mut_ptr(),
                    err.as_mut_ptr(),
                    err.len(),
                )
            };
            if !ok {
                self.context.clear();
                return Err(error_message(&err));
            }
            self.computed += n;
        }
        Ok(())
    }

    fn logp(&self, node: usize, token: u16) -> f32 {
        if token == self.vocab.unk {
            return OOV;
        }
        let row = self.vocab.row(token);
        let mut logit = 0.0;
        // SAFETY: both input slices contain DIM aligned contiguous f32 values.
        unsafe {
            vDSP_dotpr(
                row.as_ptr(),
                1,
                self.hidden[node].as_ptr(),
                1,
                &mut logit,
                DIM,
            );
        }
        let value = logit - self.lse[node];
        if value.is_finite() {
            value.min(0.)
        } else {
            OOV
        }
    }
}

fn error_message(err: &[c_char]) -> String {
    // SAFETY: the initialized buffer always ends in a NUL after snprintf.
    unsafe { CStr::from_ptr(err.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float16_inputs() {
        assert_eq!(half_float(0x3c00), 1.0);
        assert_eq!(half_float(MASKED), -10000.);
        assert_eq!(half_float(1), 2f32.powi(-24));
        assert!(half_float(0x7c00).is_infinite());
        assert!(half_float(0x7e00).is_nan());
        let mut bad = memmap2::MmapMut::map_anon(4).unwrap();
        bad.copy_from_slice(b"NVAN");
        assert!(Vocabulary::parse(bad.make_read_only().unwrap()).is_none());
    }

    #[test]
    #[ignore = "requires Nova auxiliary weights"]
    fn projection_rows_match_eager_conversion() {
        let path =
            PathBuf::from(std::env::var_os("XIAOQIU_MODEL_DIR").unwrap()).join("gpt2_ane_aux.bin");
        let file = File::open(&path).unwrap();
        // SAFETY: the test fixture is immutable. Use a private instance so
        // this test can check lazy initialization alongside model_scoring.
        let vocab = Vocabulary::parse(unsafe { Mmap::map(&file) }.unwrap()).unwrap();
        assert!(vocab.rows.iter().all(|row| row.get().is_none()));
        let token = vocab.token('秋');
        assert_ne!(token, vocab.unk);
        assert!(std::ptr::eq(vocab.row(token), vocab.row(token)));
        assert_eq!(
            vocab.rows.iter().filter(|row| row.get().is_some()).count(),
            1
        );
        let packed = &vocab.data[vocab.matrix_offset..][..vocab.rows.len() * DIM * 2];
        for (i, row) in packed.chunks_exact(DIM * 2).enumerate() {
            for (x, b) in vocab.row(i as u16).iter().zip(row.chunks_exact(2)) {
                assert_eq!(
                    x.to_bits(),
                    half_float(u16::from_le_bytes([b[0], b[1]])).to_bits()
                );
            }
        }
    }

    #[test]
    #[ignore = "set XIAOQIU_MODEL_DIR to the folder containing the Nova Core ML resources"]
    fn model_scoring() {
        let dir = PathBuf::from(std::env::var_os("XIAOQIU_MODEL_DIR").unwrap());
        for gpu in [false, true] {
            let mut scorer = Scorer::load(&dir, gpu).unwrap();
            let words = ["实验", "食盐", "誓言"].map(String::from);
            let prefixes = ["实", "食", "誓"].map(String::from);
            for (ctx, expected) in [
                ("炒菜时加一点", 1),
                ("科学家正在做", 0),
                ("他们许下了爱的", 2),
            ] {
                let scores = scorer.score(ctx, &words).unwrap();
                let best = (0..3).max_by(|&a, &b| scores[a].total_cmp(&scores[b]));
                assert_eq!(best, Some(expected));
                let nodes = scorer.computed;
                let first = scorer
                    .next(ctx, &[String::new()], &['实', '食', '誓', '💎'])
                    .unwrap();
                assert_eq!(first[0][3], OOV);
                let last = scorer.next(ctx, &prefixes, &['验', '盐', '言']).unwrap();
                assert_eq!(nodes, scorer.computed);
                for i in 0..3 {
                    assert!((scores[i] - first[0][i] - last[i][i]).abs() < 1e-4);
                }
            }
            // Force multiple independent pages of branches. The prefix tree
            // must not leak one candidate into the next or reorder results.
            let phrases: Vec<_> = (0..60)
                .map(|i| format!("{}今天天气非常好", char::from_u32(0x4e00 + i).unwrap()))
                .collect();
            let batch = scorer.score("上文", &phrases).unwrap();
            assert_eq!(batch.len(), phrases.len());
            for i in (0..phrases.len()).step_by(9) {
                let single = scorer.score("上文", &phrases[i..=i]).unwrap();
                assert!((single[0] - batch[i]).abs() < 0.5);
            }
        }
    }
}
