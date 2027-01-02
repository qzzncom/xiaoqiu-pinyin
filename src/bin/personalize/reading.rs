//! Use the same single-syllable shortlist and reading prior as the decoder.
use crate::{corpus::han, head::Head};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};
use xiaoqiu::{decoder::alphabet, dictionary::Dictionary, engine::HISTORY_CHARS, model::Scorer};

pub struct Readings {
    groups: HashMap<String, Vec<(char, f32)>>,
    single: HashMap<char, String>,
    known: HashSet<char>,
}

impl Readings {
    pub fn load(resources: &Path, model: &Scorer) -> Result<Self, String> {
        let dict =
            Dictionary::load(&resources.join("dict.bin")).map_err(|_| "无法打开小秋内置词库")?;
        let mut groups = HashMap::new();
        let mut single = HashMap::new();
        let mut ambiguous = HashSet::new();
        let mut known = HashSet::new();
        for unit in dict.syllables() {
            let mut candidates = alphabet(&dict, &unit);
            candidates.retain(|&(ch, _)| han(ch) && model.known(ch));
            // Check all dictionary readings, even when below the 120-candidate cutoff.
            for word in dict.lookup(std::slice::from_ref(&unit), usize::MAX) {
                let mut chars = word.text.chars();
                if let (Some(ch), None) = (chars.next(), chars.next()) {
                    if han(ch) && model.known(ch) {
                        if let Some(py) = single.insert(ch, unit.py.clone()) {
                            if py != unit.py {
                                ambiguous.insert(ch);
                            }
                        }
                    }
                }
            }
            if candidates.len() >= 2 {
                known.extend(candidates.iter().map(|c| c.0));
                groups.insert(unit.py, candidates);
            }
        }
        single.retain(|ch, _| known.contains(ch) && !ambiguous.contains(ch));
        if groups.is_empty() {
            return Err("未找到可用的拼音候选".into());
        }
        Ok(Self {
            groups,
            single,
            known,
        })
    }
    pub fn group(&self, ch: char) -> Option<&[(char, f32)]> {
        self.groups.get(self.single.get(&ch)?).map(Vec::as_slice)
    }
    pub fn choose(&self, texts: &[String]) -> Result<Vec<char>, String> {
        let mut counts = HashMap::new();
        for (i, text) in texts.iter().enumerate() {
            for c in text.chars().filter(|c| self.known.contains(c)) {
                let entry = counts.entry(c).or_insert((0usize, i, false));
                entry.0 += 1;
                entry.2 |= i != entry.1;
            }
        }
        let mut rows: Vec<_> = counts
            .into_iter()
            .filter(|(_, (n, _, distinct))| *n >= 3 && *distinct)
            .collect();
        rows.sort_unstable_by(|a, b| (b.1).0.cmp(&(a.1).0).then(a.0.cmp(&b.0)));
        if rows.is_empty() {
            return Err("文稿中跨段重复的汉字太少，请补充内容".into());
        }
        Ok(rows
            .into_iter()
            .take(crate::head::MAX_ROWS)
            .map(|(c, _)| c)
            .collect())
    }
    pub fn rank(
        &self,
        model: &mut Scorer,
        head: &Head,
        ctx: &str,
        py: &str,
    ) -> Result<[Vec<char>; 2], String> {
        if ctx.chars().count() > 128 || py.len() > 7 || !py.bytes().all(|b| b.is_ascii_lowercase())
        {
            return Err("请输入最多 128 字上文和一个无声调全拼音节".into());
        }
        let group = self
            .groups
            .get(py)
            .ok_or("请输入一个有效的无声调全拼音节，例如 you")?;
        let mut out = [vec![], vec![]];
        let ctx: String = ctx
            .chars()
            .skip(ctx.chars().count().saturating_sub(HISTORY_CHARS))
            .collect();
        model
            .preview(&ctx, |h, logp| {
                let delta = head.predict(h);
                let mut scores: Vec<_> = group
                    .iter()
                    .map(|&(ch, prior)| (ch, logp(ch) + prior))
                    .collect();
                for (i, res) in out.iter_mut().enumerate() {
                    if i == 1 {
                        for (ch, score) in &mut scores {
                            if let Some(j) = head.chars.iter().position(|c| c == ch) {
                                *score += delta[j];
                            }
                        }
                    }
                    scores.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
                    res.extend(scores.iter().map(|x| x.0));
                }
            })
            .map_err(|_| "模型预览失败，请检查资源")?;
        Ok(out)
    }
}
