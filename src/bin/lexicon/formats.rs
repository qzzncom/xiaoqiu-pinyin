// Import runs in the dictionary helper. Never parse external formats or
// transliterate text on the IMK thread.
use std::{borrow::Cow, collections::HashMap, fs::File, io::Read, path::Path};

const DEFAULT_FREQ: u32 = 1000;
const MAX_BYTES: usize = 96 * 1024 * 1024;
const MAX_ROWS: usize = 2_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub py: String,
    pub word: String,
    pub freq: u32,
}

#[derive(Debug)]
pub struct Parsed {
    pub rows: Vec<Row>,
    pub skipped: usize,
    pub name: Option<String>,
    pub format: String,
}

impl Parsed {
    fn new(format: &str, name: Option<String>) -> Self {
        Self {
            rows: Vec::new(),
            skipped: 0,
            name,
            format: format.to_owned(),
        }
    }

    fn push(&mut self, row: Option<Row>) -> Result<(), String> {
        match row {
            Some(_) if self.rows.len() == MAX_ROWS => {
                return Err("单个文件超过 200 万条，请分批导入。".into())
            }
            Some(item) => self.rows.push(item),
            None => self.skipped += 1,
        }
        Ok(())
    }
}

pub fn normalize(py: &str, word: &str, freq: u32) -> Result<Row, String> {
    if !(1..=10_000_000).contains(&freq) {
        return Err("词频应为 1 到 10000000 的整数。".into());
    }
    if word.chars().any(char::is_control) || py.chars().any(char::is_control) {
        return Err("拼音和词语不能包含制表符、换行符或其他控制字符。".into());
    }
    let word = word.trim();
    if word.is_empty() || word.chars().count() > 48 {
        return Err("词语长度应为 1 到 48 个字符。".into());
    }
    let mut key = String::with_capacity(py.len().min(256));
    let mut letters = 0;
    for c in py.trim().chars().flat_map(char::to_lowercase) {
        let c = match c {
            'a'..='z' => c,
            'ā' | 'á' | 'ǎ' | 'à' => 'a',
            'ē' | 'é' | 'ě' | 'è' | 'ê' => 'e',
            'ī' | 'í' | 'ǐ' | 'ì' => 'i',
            'ō' | 'ó' | 'ǒ' | 'ò' => 'o',
            'ū' | 'ú' | 'ǔ' | 'ù' => 'u',
            'ü' | 'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' => 'v',
            'ń' | 'ň' | 'ǹ' => 'n',
            'ḿ' => 'm',
            ' ' | '　' if key.ends_with([' ', '\'']) => continue,
            ' ' | '　' => ' ',
            '\'' | '’' | 'ʼ' | '＇' => {
                if key.ends_with(' ') {
                    key.pop();
                }
                if key.is_empty() || key.ends_with('\'') {
                    return Err("单引号应放在音节之间。".into());
                }
                '\''
            }
            _ => return Err("拼音应为英文字母，可用空格或单引号分隔音节。".into()),
        };
        if c != ' ' {
            letters += 1;
            if letters > 128 {
                return Err("拼音和单引号合计不能超过 128 个字符。".into());
            }
        }
        key.push(c);
    }
    if key.is_empty() || key.ends_with('\'') {
        return Err("请输入拼音或快捷码。".into());
    }
    Ok(Row {
        py: key,
        word: word.into(),
        freq,
    })
}

pub fn parse(path: &Path) -> Result<Parsed, String> {
    let file = File::open(path).map_err(|e| format!("无法打开词库文件。{e}"))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("无法读取词库信息。{e}"))?;
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return Err("请选择不超过 96 MiB 的词库文件。".into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("无法读取词库。{e}"))?;
    parse_bytes(
        &bytes,
        path.extension().and_then(|s| s.to_str()).unwrap_or(""),
    )
}

pub fn parse_bytes(bytes: &[u8], extension: &str) -> Result<Parsed, String> {
    if bytes.len() > MAX_BYTES {
        return Err("文件超过 96 MiB，请分批导入。".into());
    }
    let ext = extension.trim_start_matches('.').to_ascii_lowercase();
    let data = if bytes.starts_with(b"SGPU") {
        sgpu(bytes)?
    } else if ext == "scel" || bytes.starts_with(&[0x40, 0x15, 0, 0]) {
        scel(bytes)?
    } else {
        if matches!(ext.as_str(), "bin" | "bak") {
            return Err(
                "仅支持 SGPU 格式的搜狗明文备份。旧版、加密或其他格式请先在搜狗中导出为文本词库。"
                    .into(),
            );
        }
        let text = decode_text(bytes)?;
        if text.contains('\0') {
            return Err("文件含二进制内容，请选择文本词库或搜狗 .scel 词库。".into());
        }
        parse_text(&text, &ext)?
    };
    if data.rows.is_empty() {
        return Err(
            "未找到有效词条。请检查词库格式或编码，文本示例为「ni hao<Tab>你好<Tab>1000」。".into(),
        );
    }
    Ok(data)
}

fn utf16(bytes: &[u8], little: bool) -> Option<String> {
    if bytes.len() % 2 != 0 {
        return None;
    }
    char::decode_utf16(bytes.chunks_exact(2).map(|p| {
        if little {
            u16::from_le_bytes([p[0], p[1]])
        } else {
            u16::from_be_bytes([p[0], p[1]])
        }
    }))
    .collect::<Result<_, _>>()
    .ok()
}

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (head, tail) = self
            .0
            .split_at_checked(n)
            .ok_or("搜狗词库数据不完整，无法导入。")?;
        self.0 = tail;
        Ok(head)
    }
    fn number(&mut self) -> Result<usize, String> {
        let b = self.take(2)?;
        Ok(usize::from(u16::from_le_bytes([b[0], b[1]])))
    }
    fn field(&mut self) -> Result<&'a [u8], String> {
        let len = self.number()?;
        self.take(len)
    }
}

// SCEL stores groups of homophones, each referencing a table of UTF-16
// syllables by ID. Never interpret record extension bytes as a word weight:
// the IDs in some editions increase with the order of insertion.
fn scel(b: &[u8]) -> Result<Parsed, String> {
    const BAD: &str = "不支持或已损坏的搜狗细胞词库，请选择标准 .scel 文件。";
    let start = match b.get(..8) {
        Some([0x40, 0x15, 0, 0, 0x44, 0x43, 0x53, 1]) => 0x2628,
        Some([0x40, 0x15, 0, 0, 0x45, 0x43, 0x53, 1]) => 0x26c4,
        _ => return Err(BAD.into()),
    };
    let mut table = Cursor(b.get(0x1540..start).ok_or(BAD)?);
    let n = table.number()?;
    table.take(2)?;
    if n == 0 || n > table.0.len() / 6 {
        return Err(BAD.into());
    }
    let mut codes = HashMap::with_capacity(n);
    for _ in 0..n {
        let id = table.number()?;
        let syllable = utf16(table.field()?, true).ok_or(BAD)?;
        if syllable.is_empty()
            || syllable.len() > 16
            || !syllable
                .chars()
                .all(|x| x.is_ascii_alphabetic() || x == 'ü')
            || codes.insert(id, syllable).is_some()
        {
            return Err(BAD.into());
        }
    }
    let name = utf16(&b[0x130..0x338], true)
        .map(|s| s.split('\0').next().unwrap_or("").trim().to_owned())
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control));
    let mut data = Parsed::new("搜狗细胞词库 SCEL", name);
    // The header also records the number of individual words. Compare it
    // after decoding to catch a file truncated on an exact group boundary.
    let expected = u32::from_le_bytes(b[0x124..0x128].try_into().map_err(|_| BAD)?) as usize;
    let mut groups = Cursor(&b[start..]);
    while !groups.0.is_empty() {
        let count = groups.number()?;
        if count == 0 && groups.0.iter().all(|&b| b == 0) {
            break;
        }
        let ids = groups.field()?;
        if count == 0 || ids.is_empty() || ids.len() % 2 != 0 {
            return Err(BAD.into());
        }
        let mut py = String::new();
        for pair in ids.chunks_exact(2) {
            let id = usize::from(u16::from_le_bytes([pair[0], pair[1]]));
            if !py.is_empty() {
                py.push(' ');
            }
            py.push_str(codes.get(&id).ok_or(BAD)?);
        }
        for _ in 0..count {
            let text = groups.field()?;
            let _extra = groups.field()?;
            if text.len() % 2 != 0 {
                return Err(BAD.into());
            }
            if ids.len() > 96 || text.len() > 192 {
                data.push(None)?;
            } else {
                let word = utf16(text, true).ok_or(BAD)?;
                data.push(normalize(&py, &word, DEFAULT_FREQ).ok())?;
            }
        }
    }
    if expected != 0 && expected != data.rows.len() + data.skipped {
        return Err("搜狗词库的实际词条数与文件头不符，请检查文件是否完整。".into());
    }
    Ok(data)
}

// SGPU's syllable IDs are independent of SCEL's per-file table. Derive the
// 413 Mandarin spellings from our fixed inventory. Preserve the slot of
// each üe alias when normalizing it. Uppercase letter codes follow at 413.
fn sgpu_codes() -> Vec<&'static str> {
    include_str!("syllables.txt")
        .split_whitespace()
        .filter_map(|s| match s {
            "biang" | "cei" | "lve" | "ng" | "nve" => None,
            "lue" => Some("lve"),
            "nue" => Some("nve"),
            _ => Some(s),
        })
        .collect()
}

// Plain SGPU user-dictionary backups only. The index stores byte offsets
// relative to the start of the record area, not absolute file positions.
fn sgpu(b: &[u8]) -> Result<Parsed, String> {
    const BAD: &str = "SGPU 备份不完整或格式不兼容，请在搜狗中重新备份或导出为文本词库。";
    let u32_at = |i: usize| -> Result<usize, &str> {
        Ok(u32::from_le_bytes(b.get(i..i + 4).ok_or(BAD)?.try_into().map_err(|_| BAD)?) as usize)
    };
    let file_size = u32_at(0x10)?;
    let index = u32_at(0x38)?;
    let count = u32_at(0x40)?;
    let area = u32_at(0x44)?;
    let used = u32_at(0x4c)?;
    if count > MAX_ROWS
        || index < 0x50
        || index + count * 4 > area
        || area + used > b.len()
        || (file_size != 0 && file_size > b.len())
    {
        return Err(BAD.into());
    }
    let records = if used == 0 {
        &b[area..]
    } else {
        &b[area..area + used]
    };
    let codes = sgpu_codes();
    let mut data = Parsed::new("搜狗用户词库 BIN（SGPU）", None);
    for i in 0..count {
        let pos = u32_at(index + i * 4)?;
        let mut record = Cursor(records.get(pos..).ok_or(BAD)?);
        let weight = record.number()?.max(1);
        record.take(7)?;
        let ids = record.field()?;
        record.take(2)?;
        let text = record.field()?;
        if ids.len() % 2 != 0 || text.len() % 2 != 0 {
            return Err(BAD.into());
        }
        if ids.is_empty() || ids.len() > 256 || text.len() > 194 {
            data.push(None)?;
            continue;
        }
        let mut py = String::new();
        for pair in ids.chunks_exact(2) {
            let id = usize::from(u16::from_le_bytes([pair[0], pair[1]]));
            if !py.is_empty() {
                py.push(' ');
            }
            match id {
                413..=438 => py.push((b'a' + (id - 413) as u8) as char),
                // Do not drop individual digits or unsupported symbols,
                // which would silently shorten a user's key.
                439.. => {
                    py.clear();
                    break;
                }
                _ => py.push_str(codes.get(id).ok_or(BAD)?),
            }
        }
        let word = utf16(text, true).ok_or(BAD)?;
        data.push(normalize(&py, word.trim_end_matches('\0'), weight as u32).ok())?;
    }
    Ok(data)
}

fn decode_text(bytes: &[u8]) -> Result<Cow<'_, str>, String> {
    let bad = "无法识别文本编码，请使用 UTF-8、UTF-16、GBK 或 GB18030。";
    for (bom, little) in [([0xff, 0xfe], true), ([0xfe, 0xff], false)] {
        if let Some(rest) = bytes.strip_prefix(&bom) {
            return utf16(rest, little)
                .map(Cow::Owned)
                .ok_or_else(|| bad.into());
        }
    }
    if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return std::str::from_utf8(rest)
            .map(Cow::Borrowed)
            .map_err(|_| bad.into());
    }
    // Sogou can also write UTF-16LE without a BOM. Check for ASCII
    // pinyin/delimiters in repeated two-byte code units.
    if bytes.len() % 2 == 0
        && bytes
            .chunks_exact(2)
            .take(512)
            .filter(|p| p[1] == 0 && p[0].is_ascii() && p[0] != 0)
            .count()
            >= 2
    {
        return utf16(bytes, true).map(Cow::Owned).ok_or_else(|| bad.into());
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Ok(Cow::Borrowed(s));
    }
    if bytes.contains(&0) {
        return Err(bad.into());
    }
    apple::convert(bytes, false)
        .map(Cow::Owned)
        .ok_or_else(|| bad.into())
}

#[cfg(target_os = "macos")]
mod apple {
    use std::{ffi::c_void, ptr};
    type Ref = *const c_void;
    const UTF8: u32 = 0x08000100;
    const GB18030: u32 = 0x0632;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithBytes(
            allocator: Ref,
            bytes: *const u8,
            len: isize,
            encoding: u32,
            external: u8,
        ) -> Ref;
        fn CFStringCreateMutableCopy(allocator: Ref, capacity: isize, text: Ref) -> Ref;
        fn CFStringTransform(text: Ref, range: *mut c_void, method: Ref, reverse: u8) -> u8;
        static kCFStringTransformMandarinLatin: Ref;
        fn CFStringGetLength(text: Ref) -> isize;
        fn CFStringGetCString(text: Ref, buffer: *mut u8, size: isize, encoding: u32) -> u8;
        fn CFRelease(object: Ref);
    }
    struct Owned(Ref);
    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: each non-null CF Create result has one owner here.
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) }
            }
        }
    }
    pub(super) fn convert(bytes: &[u8], transliterate: bool) -> Option<String> {
        // SAFETY: creation copies the input slice. Transform is only called
        // on our unshared mutable copy. All non-null handles live through
        // extraction. The byte buffer length includes the terminating NUL.
        unsafe {
            let mut s = Owned(CFStringCreateWithBytes(
                ptr::null(),
                bytes.as_ptr(),
                bytes.len() as isize,
                if transliterate { UTF8 } else { GB18030 },
                0,
            ));
            if s.0.is_null() {
                return None;
            }
            if transliterate {
                s = Owned(CFStringCreateMutableCopy(ptr::null(), 0, s.0));
                if s.0.is_null()
                    || CFStringTransform(s.0, ptr::null_mut(), kCFStringTransformMandarinLatin, 0)
                        == 0
                {
                    return None;
                }
            }
            let mut result = vec![0u8; CFStringGetLength(s.0) as usize * 3 + 1];
            if CFStringGetCString(s.0, result.as_mut_ptr(), result.len() as isize, UTF8) == 0 {
                return None;
            }
            result.truncate(result.iter().position(|&b| b == 0)?);
            String::from_utf8(result).ok()
        }
    }
}
#[cfg(not(target_os = "macos"))]
mod apple {
    pub(super) fn convert(_: &[u8], _: bool) -> Option<String> {
        None
    }
}

// One record per line. Quoted CSV cells may contain commas and doubled
// quotes. Multiline entries are deliberately excluded from the phrase table.
fn csv(line: &str) -> Option<Vec<String>> {
    let mut fields = Vec::new();
    let mut value = String::new();
    let mut quoted = false;
    let mut closed = false;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                it.next();
                value.push('"');
            }
            '"' if quoted => {
                quoted = false;
                closed = true;
            }
            '"' if !closed && value.trim().is_empty() => {
                quoted = true;
                value.clear();
            }
            ',' if !quoted => {
                fields.push(std::mem::take(&mut value));
                closed = false;
            }
            _ if closed && !c.is_whitespace() => return None,
            _ => value.push(c),
        }
    }
    if quoted {
        return None;
    }
    fields.push(value);
    Some(fields)
}

fn freq(s: &str) -> Option<u32> {
    match s.trim() {
        "" => Some(DEFAULT_FREQ),
        value if value.ends_with('%') => {
            let percentage = value.strip_suffix('%')?.parse::<f32>().ok()?;
            (0.0..=100.)
                .contains(&percentage)
                .then(|| (percentage * 10.).round().max(1.) as u32)
        }
        value => value.parse().ok(),
    }
}

fn columns(fields: &[&str], word_first: bool) -> Option<Row> {
    let (a, b, weight) = match fields {
        [a, b] => (*a, *b, DEFAULT_FREQ),
        [a, b, c] if freq(c).is_some() => (*a, *b, freq(c)?),
        [a, b, c] if freq(a).is_some() => (*b, *c, freq(a)?),
        [a, b, c] if freq(b).is_some() => (*a, *c, freq(b)?),
        _ => return None,
    };
    let (a, b) = if word_first { (b, a) } else { (a, b) };
    normalize(a, b, weight)
        .or_else(|_| normalize(b, a, weight))
        .ok()
}

fn han(word: &str) -> bool {
    !word.is_empty() && word.chars().count() <= 48 && word.chars().all(|ch| {
        matches!(ch, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{20000}'..='\u{323af}')
    })
}
fn infer(word: &str, weight: u32, inferred: &mut bool) -> Option<Row> {
    if !han(word) {
        return None;
    }
    let py = apple::convert(word.as_bytes(), true)?;
    let result = normalize(&py, word, weight).ok()?;
    *inferred = true;
    Some(result)
}

fn text_row(line: &str, word_first: bool, inferred: &mut bool) -> Option<Row> {
    if line.len() > 4096 {
        return None;
    }
    // Sogou custom phrases are key,position=literal. Ignore the position
    // rather than storing it as an arbitrary frequency.
    if !line.contains('\t') {
        if let Some((prefix, literal)) = line.split_once('=') {
            if let Some((key, position)) = prefix.split_once(',') {
                if position.trim().parse::<u8>().is_ok()
                    && key.chars().all(|c| c.is_ascii_alphabetic())
                {
                    return normalize(key, literal, DEFAULT_FREQ).ok();
                }
            }
        }
    }
    let csv_fields;
    let mut fields: Vec<&str> = if line.contains('\t') {
        line.split('\t').map(str::trim).collect()
    } else if line.contains(',') {
        csv_fields = csv(line)?;
        csv_fields.iter().map(|s| s.trim()).collect()
    } else {
        let mut words = line.split_whitespace().collect::<Vec<_>>();
        if words.len() > 3 || (words.len() == 3 && !words.iter().any(|x| freq(x).is_some())) {
            let weight = words
                .last()
                .and_then(|x| freq(x))
                .map(|w| {
                    words.pop();
                    w
                })
                .unwrap_or(DEFAULT_FREQ);
            return normalize(&words[1..].join(" "), words[0], weight)
                .or_else(|_| {
                    normalize(
                        &words[..words.len() - 1].join(" "),
                        words.last().unwrap(),
                        weight,
                    )
                })
                .ok();
        }
        words
    };
    while fields.last() == Some(&"") {
        fields.pop();
    }
    match fields.as_slice() {
        [word] => infer(word, DEFAULT_FREQ, inferred),
        [word, n] if freq(n).is_some() && han(word) => infer(word, freq(n)?, inferred),
        [word, "", n] if han(word) => infer(word, freq(n)?, inferred),
        _ => columns(&fields, word_first),
    }
}

fn parse_text(text: &str, ext: &str) -> Result<Parsed, String> {
    let rime = matches!(ext, "yaml" | "yml" | "dict.yaml")
        || text
            .lines()
            .find(|s| !s.trim().is_empty() && !s.trim_start().starts_with('#'))
            .is_some_and(|s| s.trim() == "---");
    let mut data = Parsed::new(
        if rime {
            "Rime 词库"
        } else if ext == "csv" {
            "CSV"
        } else if ext == "tsv" {
            "TSV"
        } else {
            "文本词库"
        },
        None,
    );
    let mut header = false;
    let mut inferred = false;
    let mut word_first = rime;
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if rime && line == "---" {
            header = true;
            continue;
        }
        if header {
            if line == "..." {
                header = false;
            } else if let Some(name) = line.strip_prefix("name:") {
                let name = name.trim().trim_matches(['"', '\'']);
                if !name.is_empty() && name.len() <= 256 && !name.chars().any(char::is_control) {
                    data.name = Some(name.to_owned());
                }
            }
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            continue;
        }
        if data.rows.is_empty() {
            let mut fields = line
                .split([',', '\t'])
                .take(3)
                .map(|s| s.trim().trim_matches('"').to_ascii_lowercase());
            let first = fields.next().unwrap_or_default();
            let second = fields.next().unwrap_or_default();
            let is_py = |s: &str| matches!(s, "拼音" | "编码" | "py" | "pinyin" | "code");
            let is_word =
                |s: &str| matches!(s, "词语" | "词条" | "短语" | "word" | "text" | "phrase");
            if (is_word(&first) && is_py(&second) || is_word(&second) && is_py(&first))
                && matches!(
                    fields.next().as_deref(),
                    None | Some("词频" | "权重" | "freq" | "frequency" | "weight")
                )
            {
                word_first = is_word(&first);
                continue;
            }
        }
        data.push(text_row(line, word_first, &mut inferred))?;
    }
    if header {
        return Err("Rime 词库缺少以 ... 结束的文件头。".into());
    }
    if inferred {
        data.format.push_str("（含自动注音）");
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(b: &mut Vec<u8>, s: &str) {
        let text = s
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        b.extend_from_slice(&(text.len() as u16).to_le_bytes());
        b.extend(text);
    }
    fn sample(version: u8) -> Vec<u8> {
        let mut b = vec![0u8; 0x1540];
        b[..8].copy_from_slice(&[0x40, 0x15, 0, 0, version, 0x43, 0x53, 1]);
        b[0x124] = 2;
        b[0x130..0x132].copy_from_slice(&('秋' as u16).to_le_bytes());
        b.extend(2u32.to_le_bytes());
        for (id, py) in [(92u16, "qiu"), (2, "xiao")] {
            b.extend(id.to_le_bytes());
            field(&mut b, py);
        }
        b.resize(if version == 0x44 { 0x2628 } else { 0x26c4 }, 0);
        b.extend_from_slice(&[2, 0, 4, 0, 2, 0, 92, 0]);
        field(&mut b, "小秋");
        b.extend_from_slice(&[4, 0, 255, 255, 255, 255]);
        field(&mut b, "小球");
        b.extend_from_slice(&[0, 0]);
        b
    }

    #[test]
    fn scel_versions_and_invalid_lengths() {
        for version in [0x44, 0x45] {
            let mut b = sample(version);
            let data = parse_bytes(&b, "SCEL").unwrap();
            assert_eq!(data.name.as_deref(), Some("秋"));
            assert_eq!(
                data.rows,
                ["小秋", "小球"].map(|w| normalize("xiao qiu", w, 1000).unwrap())
            );
            for n in [0, 3, 8, 0x1540, b.len() - 9, b.len() - 1] {
                assert!(parse_bytes(&b[..n], "scel").is_err());
            }
            b[0x124] = 3;
            assert!(parse_bytes(&b, "scel").is_err());
            b[0x124] = 2;
            b[0x1546] = 255;
            assert!(parse_bytes(&b, "scel").is_err());
        }
    }

    #[test]
    fn personal_and_rime() {
        let input="# 拼音\t词条\t词频\r\npy\tword\t999\nxQ\t我爱小秋\t1\nNÜ   hái\t女孩\t200\nXi'an\t西安\t2000\nbad$\t错\n";
        let t = parse_bytes(input.as_bytes(), "tsv").unwrap();
        assert_eq!(t.skipped, 1);
        assert_eq!(t.rows.len(), 4);
        assert_eq!(t.rows[2].py, "nv hai");
        assert_eq!(t.rows[3].py, "xi'an");
        for r in t.rows {
            let serial = format!("{}\t{}\t{}\n", r.py, r.word, r.freq);
            assert_eq!(parse_bytes(serial.as_bytes(), "tsv").unwrap().rows, vec![r]);
        }
        let rime = "---\nname: user\nversion: 1\n...\n小秋\txiao qiu\t333\n苹果\tping guo\t50%";
        let y = parse_bytes(rime.as_bytes(), "yaml").unwrap();
        assert_eq!(y.name.as_deref(), Some("user"));
        assert_eq!(y.rows[0].freq, 333);
        assert_eq!(y.rows[1].freq, 500);
    }

    #[test]
    fn csv_sogou_text_and_utf16() {
        let text = "word,pinyin,frequency\n\"Hello, \"\"Mac\"\"\",hm,99\n网络,wang'luo,8\n";
        let parsed = parse_bytes(text.as_bytes(), "csv").unwrap();
        assert_eq!(parsed.rows[0].word, "Hello, \"Mac\"");
        assert_eq!(parsed.rows[1].py, "wang'luo");
        assert_eq!(parsed.skipped, 0);
        let text = "; my phrases\nxq,1=小秋,你好\n随笔 sui bi 500\n";
        let bytes = text
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        for b in [bytes.clone(), [&[0xffu8, 0xfe][..], &bytes].concat()] {
            let r = parse_bytes(&b, "txt").unwrap();
            assert_eq!(r.rows[0], normalize("xq", "小秋,你好", 1000).unwrap());
            assert_eq!(r.rows[1], normalize("sui bi", "随笔", 500).unwrap());
        }
        assert!(parse_bytes(b"\xff\xfe\x12", "txt").is_err());
    }

    #[test]
    fn validate_shortcuts() {
        assert!(normalize("xq", "小\n秋", 1).is_err());
        assert!(normalize("abc", "你好", 0).is_err());
        assert!(normalize("ab'", "你好", 1).is_err());
        assert!(normalize("abc", &"词".repeat(49), 1).is_err());
        assert!(normalize(&"z".repeat(129), "词", 1).is_err());
        assert_eq!(normalize("Á ’ Bc", "S.A.", 1).unwrap().py, "a'bc");
    }

    // ID values from the SGPU format, deliberately independent of the
    // syllables.txt indices used to construct the table above.
    fn sgpu_fixture() -> Vec<u8> {
        let entries: &[(&str, &[u16], u16)] = &[
            ("你好", &[219, 117], 38),
            ("中国\0", &[395, 112], 127),
            ("AI", &[413, 421], 0),
            ("Z9", &[438, 448], 1),
        ];
        let mut b = vec![0; 0x80 + 4 * entries.len()];
        b[..4].copy_from_slice(b"SGPU");
        let area = b.len();
        for (i, (word, codes, weight)) in entries.iter().enumerate() {
            let start = 0x80 + 4 * i;
            let offset = (b.len() - area) as u32;
            b[start..start + 4].copy_from_slice(&offset.to_le_bytes());
            b.extend(weight.to_le_bytes());
            b.extend([0; 7]);
            b.extend(((codes.len() * 2) as u16).to_le_bytes());
            b.extend(codes.iter().flat_map(|c| c.to_le_bytes()));
            b.extend([0; 2]);
            field(&mut b, word);
        }
        let size = b.len();
        for (start, v) in [
            (0x10, size),
            (0x38, 0x80),
            (0x3c, entries.len() * 4),
            (0x40, entries.len()),
            (0x44, area),
            (0x48, size - area),
            (0x4c, size - area),
        ] {
            b[start..start + 4].copy_from_slice(&(v as u32).to_le_bytes());
        }
        b
    }

    #[test]
    fn sgpu_pinyin_and_offsets() {
        let codes = sgpu_codes();
        assert_eq!(codes.len(), 413);
        assert_eq!(
            [codes[0], codes[187], codes[231], codes[324], codes[412]],
            ["a", "lve", "nve", "tei", "zuo"]
        );
        let mut b = sgpu_fixture();
        let data = parse_bytes(&b, "BIN").unwrap();
        assert_eq!(data.skipped, 1);
        assert_eq!(
            data.rows,
            [
                normalize("ni hao", "你好", 38).unwrap(),
                normalize("zhong guo", "中国", 127).unwrap(),
                normalize("a i", "AI", 1).unwrap(),
            ]
        );
        b[0x80..0x88].rotate_left(4);
        assert_eq!(parse_bytes(&b, "bin").unwrap().rows[0].word, "中国");
    }

    #[test]
    fn reject_unsupported_and_truncated_backups() {
        assert!(parse_bytes(b"plain text", "bin")
            .unwrap_err()
            .contains("文本词库"));
        let original = sgpu_fixture();
        for n in [0, 4, 0x3c, 0x50, 0x80, original.len() - 1] {
            assert!(parse_bytes(&original[..n], "bin").is_err());
        }
        for off in [0x38, 0x40, 0x44, 0x4c, 0x80, 0x90 + 9, 0x90 + 17] {
            let mut b = original.clone();
            b[off..off + 4].fill(0xff);
            assert!(parse_bytes(&b, "bin").is_err());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn gbk_and_local_readings() {
        let gb = parse_bytes(b"ni hao\t\xc4\xe3\xba\xc3\n", "txt").unwrap();
        assert_eq!(gb.rows[0].word, "你好");
        let a = parse_bytes("小秋\n北京\n".as_bytes(), "txt").unwrap();
        assert_eq!(a.rows[0].py, "xiao qiu");
        assert!(a.format.contains("含自动注音"));
    }
}
