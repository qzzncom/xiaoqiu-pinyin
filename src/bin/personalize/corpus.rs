//! Local, explicitly selected writing only. No raw text is written or logged.
use std::{
    collections::HashSet,
    fs::{self, File},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub struct Corpus {
    pub train: Vec<String>,
    pub valid: Vec<String>,
    pub skipped: usize,
    pub duplicates: usize,
    pub documents: usize,
    pub truncated: bool,
}

const MAX_FILE: usize = 8 * 1024 * 1024;
const MAX_TOTAL: usize = 32 * 1024 * 1024;
const MIN_TRAIN: usize = 256;
const MIN_VALID: usize = 64;

// Read only the main document body, never resolve relationships or open
// attachments. Pass the open file on stdin, not a document path in argv.
// The isolated interpreter uses only the system standard library.
const DOCX: &str = r#"
import io, sys, zipfile, xml.parsers.expat
limit = int(sys.argv[1])
data = sys.stdin.buffer.read(limit + 1)
if len(data) > limit: raise ValueError()
with zipfile.ZipFile(io.BytesIO(data)) as z:
    infos = [i for i in z.infolist() if i.filename == 'word/document.xml']
    if len(infos) != 1 or infos[0].file_size > limit: raise ValueError()
    if infos[0].compress_type not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED): raise ValueError()
    with z.open(infos[0]) as f: payload = f.read(limit + 1)
if len(payload) > limit: raise ValueError()
ns = ('http://schemas.openxmlformats.org/wordprocessingml/2006/main',
      'http://purl.oclc.org/ooxml/wordprocessingml/main')
stack = []
def reject(*args): raise ValueError()
def start(tag, attrs):
    if len(stack) >= 128: reject()
    uri, _, name = tag.rpartition('}')
    if uri not in ns: name = ''
    if name in ('del','moveFrom','drawing','pict','object','txbxContent') or (stack and stack[-1] is None):
        name = None
    stack.append(name)
def end(tag):
    if stack.pop() == 'p': sys.stdout.buffer.write(b'\n')
def text(s):
    if stack and stack[-1] == 't' and 'body' in stack:
        sys.stdout.buffer.write(s.encode('utf-8'))
p = xml.parsers.expat.ParserCreate(namespace_separator='}')
p.StartDoctypeDeclHandler = p.ExternalEntityRefHandler = reject
p.StartElementHandler, p.EndElementHandler, p.CharacterDataHandler = start, end, text
p.Parse(payload, True)
"#;

fn read(path: &Path) -> Result<(String, bool, usize), &'static str> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let markdown = matches!(ext.as_str(), "md" | "markdown");
    if !markdown && !matches!(ext.as_str(), "txt" | "docx") {
        return Err("仅支持 UTF-8 TXT、Markdown 和 DOCX 文件");
    }
    let meta = fs::symlink_metadata(path).map_err(|_| "无法读取文件属性")?;
    if !meta.is_file() {
        return Err("请选择普通文件，不能使用目录或符号链接");
    }
    if meta.len() > MAX_FILE as u64 {
        return Err("单个文件不得超过 8 MiB");
    }
    let file = File::open(path).map_err(|_| "无法打开文件")?;
    let opened = file.metadata().map_err(|_| "无法读取文件属性")?;
    if !opened.is_file() || (opened.dev(), opened.ino()) != (meta.dev(), meta.ino()) {
        return Err("文件在打开时已被替换，请重新选择");
    }
    let bytes = if ext == "docx" {
        let result = Command::new("/usr/bin/python3")
            .env_clear()
            .args(["-I", "-B", "-S", "-c", DOCX, &MAX_FILE.to_string()])
            .stdin(Stdio::from(file))
            .stderr(Stdio::null())
            .output()
            .map_err(|_| "读取 DOCX 需要系统 Python 3，请先另存为 UTF-8 TXT")?;
        if !result.status.success() {
            return Err("无法安全读取 DOCX 正文，请另存为 UTF-8 TXT");
        }
        result.stdout
    } else {
        let mut data = Vec::new();
        file.take(MAX_FILE as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| "无法读取正文")?;
        data
    };
    if bytes.len() > MAX_FILE {
        return Err("单个文件的正文不得超过 8 MiB");
    }
    let cost = bytes.len().max(meta.len() as usize);
    let text = String::from_utf8(bytes).map_err(|_| "请将文本另存为 UTF-8")?;
    if text.contains('\0') {
        return Err("检测到二进制数据，请另存为 UTF-8 文本");
    }
    Ok((text, markdown, cost))
}

pub(crate) use xiaoqiu::head::han;

fn sensitive(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    if [
        "@",
        "＠",
        "://",
        "www.",
        "http:",
        "https:",
        "mailto:",
        "sk-",
        "ghp_",
        "github_pat_",
        "password",
        "secret",
        "apikey",
        "api-key",
        "api_key",
        "token=",
        "token:",
        "token：",
        "bearer",
        "accesskey",
        "-----begin",
        "私钥",
        "密码",
        "密钥",
        "验证码",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
    {
        return true;
    }
    // Bare ASCII domains also occur in links without a URL scheme.
    if lower.as_bytes().windows(4).any(|s| {
        s[0].is_ascii_alphanumeric()
            && s[1] == b'.'
            && s[2].is_ascii_alphabetic()
            && s[3].is_ascii_alphabetic()
    }) {
        return true;
    }
    let (mut digits, mut opaque) = (0, 0);
    for c in line.chars() {
        if c.is_ascii_digit() || ('０'..='９').contains(&c) {
            digits += 1;
        } else if !matches!(c, '-' | '－' | '(' | ')') {
            digits = 0;
        }
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
            opaque += 1;
        } else {
            opaque = 0;
        }
        if digits >= 7 || opaque >= 24 {
            return true;
        }
    }
    false
}

fn clean(
    text: &str,
    markdown: bool,
    seen: &mut HashSet<String>,
    corpus: &mut Corpus,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for raw in text.trim_start_matches('\u{feff}').split(['\n', '\r']) {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if markdown {
            let first = line.chars().next().unwrap();
            let ticks = line.chars().take_while(|&c| c == first).count();
            if let Some((marker, width)) = fence {
                if first == marker && ticks >= width && ticks == line.len() {
                    fence = None;
                }
                corpus.skipped += 1;
                continue;
            }
            if matches!(first, '`' | '~') && ticks >= 3 {
                fence = Some((first, ticks));
                corpus.skipped += 1;
                continue;
            }
            if first == '>'
                || raw.starts_with("    ")
                || raw.starts_with('\t')
                || line.contains('`')
            {
                corpus.skipped += 1;
                continue;
            }
        }
        let line = if markdown {
            line.trim_start_matches(['#', '-', '*', '+'])
        } else {
            line
        };
        let line: String = line
            .chars()
            .filter(|c| !c.is_whitespace() && !c.is_control())
            .collect();
        let n = line.chars().count();
        let count = line.chars().filter(|&c| han(c)).count();
        if count < 6 || count * 3 < n || sensitive(&line) {
            corpus.skipped += 1;
            continue;
        }
        // Equal-length, non-overlapping blocks avoid tiny tails in long lines.
        let blocks = n.div_ceil(160);
        let mut chars = line.chars();
        for i in 0..blocks {
            let width = n / blocks + usize::from(i < n % blocks);
            let part: String = chars.by_ref().take(width).collect();
            if part.chars().filter(|&c| han(c)).count() < 6 {
                corpus.skipped += 1;
            } else if !seen.insert(part.clone()) {
                corpus.duplicates += 1;
            } else {
                out.push(part);
            }
        }
    }
    out
}

fn chinese(rows: &[String]) -> usize {
    rows.iter()
        .flat_map(|s| s.chars())
        .filter(|&c| han(c))
        .count()
}

// Prefer a complete suffix closest to 20% of the available Han characters.
fn boundary(sizes: &[usize]) -> Option<usize> {
    let all: usize = sizes.iter().sum();
    let mut prefix = 0;
    sizes
        .iter()
        .enumerate()
        .filter_map(|(i, size)| {
            prefix += size;
            (prefix >= MIN_TRAIN && all - prefix >= MIN_VALID)
                .then_some((i + 1, (all - prefix).abs_diff(all / 5)))
        })
        .min_by_key(|v| v.1)
        .map(|v| v.0)
}

fn holdout(groups: &mut Vec<Vec<String>>, seen: &mut HashSet<String>) -> Option<Vec<Vec<String>>> {
    if groups.len() != 1 {
        let mut sizes: Vec<_> = groups.iter().map(|g| chinese(g)).collect();
        if let Some(index) = boundary(&sizes) {
            return Some(groups.split_off(index));
        }
        // The first document might be too short for training but large enough
        // for validation. Keep the original order within each partition.
        sizes.reverse();
        let index = groups.len() - boundary(&sizes)?;
        let train = groups.split_off(index);
        return Some(std::mem::replace(groups, train));
    }

    let rows = &mut groups[0];
    let sizes: Vec<_> = rows
        .iter()
        .map(|s| s.chars().filter(|&ch| han(ch)).count())
        .collect();
    if let Some(index) = boundary(&sizes) {
        return Some(vec![rows.split_off(index)]);
    }
    // For short essays the only usable boundary can be inside a block.
    let all: usize = sizes.iter().sum();
    if all < MIN_TRAIN + MIN_VALID {
        return None;
    }
    let mut needed = all - all / 5;
    for (i, n) in sizes.into_iter().enumerate() {
        if n <= needed {
            needed -= n;
            continue;
        }
        let (cut, _) = rows[i]
            .char_indices()
            .filter(|&(_, c)| han(c))
            .nth(needed)?;
        let tail = rows[i].split_off(cut);
        if !seen.insert(rows[i].clone()) || !seen.insert(tail.clone()) {
            return None;
        }
        let mut valid = rows.split_off(i + 1);
        valid.insert(0, tail);
        return Some(vec![valid]);
    }
    None
}

pub fn prepare(files: &[PathBuf], max_chars: usize) -> Result<Corpus, String> {
    if files.is_empty() || files.len() > 128 {
        return Err("请选择 1 到 128 篇文稿".into());
    }
    let mut corpus = Corpus {
        train: vec![],
        valid: vec![],
        skipped: 0,
        duplicates: 0,
        documents: 0,
        truncated: false,
    };
    let mut total = 0;
    let mut seen = HashSet::new();
    let mut groups = Vec::new();
    for (i, path) in files.iter().enumerate() {
        let (text, md, bytes) = read(path).map_err(|e| format!("第 {} 个文件：{e}", i + 1))?;
        total += bytes;
        if total > MAX_TOTAL {
            return Err("文稿总量不能超过 32 MiB".into());
        }
        let parts = clean(&text, md, &mut seen, &mut corpus);
        if !parts.is_empty() {
            groups.push(parts);
        }
    }
    corpus.documents = groups.len();
    let validation = holdout(&mut groups, &mut seen)
        .ok_or("清洗去重后需要至少 256 个训练汉字和 64 个独立验证汉字，请补充不同段落或文稿")?;
    // Use all clean text if it fits, otherwise protect the validation budget.
    let train_chars: usize = groups.iter().flatten().map(|s| s.chars().count()).sum();
    corpus.truncated = train_chars
        + validation
            .iter()
            .flatten()
            .map(|s| s.chars().count())
            .sum::<usize>()
        > max_chars;
    let valid_quota = (max_chars / 5).max(max_chars.saturating_sub(train_chars));
    let mut budget = max_chars;
    for (parts, set, quota) in [
        (validation, &mut corpus.valid, valid_quota),
        (groups, &mut corpus.train, max_chars),
    ] {
        let start = budget;
        for mut part in parts.into_iter().flatten() {
            let remaining = budget.min(quota - (start - budget));
            if remaining == 0 {
                break;
            }
            if let Some((at, _)) = part.char_indices().nth(remaining) {
                part.truncate(at);
                if !seen.insert(part.clone()) {
                    corpus.duplicates += 1;
                    continue;
                }
            }
            budget -= part.chars().count();
            set.push(part);
        }
    }
    if chinese(&corpus.train) < MIN_TRAIN || chinese(&corpus.valid) < MIN_VALID {
        return Err(
            "当前字数上限内需要至少 256 个训练汉字和 64 个验证汉字，请提高上限或补充文稿".into(),
        );
    }
    Ok(corpus)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    // Only artificial text is written to this test-specific directory.
    struct Samples(PathBuf);
    impl Samples {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "xiaoqiu-test-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
        fn write(&self, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
            let file = self.0.join(name);
            fs::write(&file, text).unwrap();
            file
        }
    }
    impl Drop for Samples {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    fn passage(start: u32, count: u32) -> String {
        (0..count)
            .map(|i| char::from_u32(0x4e00 + start + i).unwrap())
            .collect()
    }

    #[test]
    fn original_documents_are_never_mixed() {
        let tmp = Samples::new();
        let files: Vec<_> = (0..5)
            .map(|i| tmp.write(&format!("{i}.txt"), passage(i * 512, 512)))
            .collect();
        let c = prepare(&files, 24_000).unwrap();
        assert_eq!(c.train.concat(), passage(0, 2048));
        assert_eq!(c.valid.concat(), passage(2048, 512));
        assert_eq!(c.documents, 5);
        let short = prepare(&files, 500).unwrap();
        assert_eq!(short.train.concat(), passage(0, 400));
        assert_eq!(short.valid.concat(), passage(2048, 100));
        assert_eq!(prepare(&files, 500).unwrap().train, short.train);
        assert!(prepare(&files, 310).is_err());
    }

    #[test]
    fn single_file_is_split_into_disjoint_blocks() {
        let tmp = Samples::new();
        let line = passage(0, 1001);
        let file = tmp.write("single.TXT", &line);
        let c = prepare(&[file], 24_000).unwrap();
        assert_eq!(c.documents, 1);
        assert_eq!(c.train.concat() + &c.valid.concat(), line);
        assert!(c
            .train
            .iter()
            .chain(&c.valid)
            .all(|s| s.chars().count() <= 160));
    }

    #[test]
    fn minimum_essay_and_short_first_document() {
        let tmp = Samples::new();
        let essay = tmp.write("essay.txt", passage(0, 320));
        let c = prepare(std::slice::from_ref(&essay), 320).unwrap();
        assert_eq!(c.train.concat(), passage(0, 256));
        assert_eq!(c.valid.concat(), passage(256, 64));
        let smaller = tmp.write("brief.txt", passage(320, 120));
        let c = prepare(&[smaller, essay], 440).unwrap();
        assert_eq!(c.train.concat(), passage(0, 320));
        assert_eq!(c.valid.concat(), passage(320, 120));
    }

    #[test]
    fn deduplicates_across_files_before_holdout() {
        let tmp = Samples::new();
        let a = passage(0, 300);
        let b = passage(300, 96);
        let c = prepare(
            &[
                tmp.write("a.txt", &a),
                tmp.write("copy.txt", &a),
                tmp.write("b.md", format!("{a}\n{b}")),
            ],
            1000,
        )
        .unwrap();
        assert_eq!(c.documents, 2);
        assert_eq!(c.duplicates, 4);
        assert_eq!(c.train.concat(), a);
        assert_eq!(c.valid.concat(), b);
    }

    #[test]
    fn removes_code_duplicates_and_sensitive_lines_before_splitting() {
        let tmp = Samples::new();
        let a = passage(0, 130);
        let b = passage(130, 130);
        let c = passage(260, 65);
        let md = format!(
            "\u{feff}## {a}\r\n\r\n~~~rust\n示例代码中的注释\n~~~\n\
             ````\n```\n嵌套代码不应导入\n````\n\
             > 他人引用不应导入\n正文中的`代码`片段\n\
             相关资料请参见网站 https://example.org\n\
             相关资料请参见网站 example.org/sub\n\
             我的电子邮箱地址是 mail@example.net\n\
             这是我的手机号码 １３８ ００００ ００００\n\
             这是我的测试编号 012-3456\n\
             这是我的测试代码 API_KEY = abc\n\
             不应该保存这段文字 abcdefghijklmnopqrstuvwxyz\n\
             过短\n- {b}\n{}\n{c}\n",
            a.replace('一', " 一 ")
        );
        let file = tmp.write("personal.markdown", md);
        let data = prepare(&[file], 24_000).unwrap();
        assert_eq!(data.train, vec![a, b]);
        assert_eq!(data.valid, vec![c]);
        assert_eq!(data.duplicates, 1);
        assert_eq!(data.skipped, 17);
    }

    #[test]
    fn refuses_bad_files_without_names_or_content() {
        let tmp = Samples::new();
        let directory = tmp.0.join("confidential.txt");
        fs::create_dir(&directory).unwrap();
        let link = tmp.0.join("confidential-link.txt");
        let short = tmp.write("confidential-short.txt", "不足以训练这组语料");
        symlink(&short, &link).unwrap();
        let huge = tmp.0.join("confidential-huge.txt");
        File::create(&huge)
            .unwrap()
            .set_len(MAX_FILE as u64 + 1)
            .unwrap();
        for path in [
            directory,
            link,
            short,
            huge,
            tmp.write("confidential-invalid.txt", [0xff, 0xfe]),
            tmp.write("confidential-binary.txt", b"\0"),
            tmp.write("confidential-other.pdf", b""),
        ] {
            let error = prepare(&[path], 24_000).err().unwrap();
            assert!(!error.contains("confidential") && !error.contains("不足以训练"));
        }
        assert!(prepare(&[], 24_000).is_err());
        assert!(prepare(&vec![PathBuf::new(); 129], 24_000).is_err());
    }

    #[test]
    fn docx_extracts_only_body_and_rejects_dtd() {
        let tmp = Samples::new();
        let path = tmp.0.join("test.docx");
        let zip = |prefix: &str| {
            let status = Command::new("/usr/bin/python3")
                .args([
                    "-I",
                    "-B",
                    "-S",
                    "-c",
                    r#"
import sys, zipfile
with zipfile.ZipFile(sys.argv[1], 'w', compression=zipfile.ZIP_DEFLATED) as z:
    z.writestr('word/document.xml', sys.argv[2] + """
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
 <w:body><w:p><w:r><w:t>有效</w:t></w:r><w:del><w:r><w:t>已删除</w:t></w:r></w:del>
 <w:r><w:t>正文</w:t></w:r></w:p></w:body>
</w:document>""")
    z.writestr('word/comments.xml', '<irrelevant>批注</irrelevant>')
"#,
                ])
                .arg(&path)
                .arg(prefix)
                .status()
                .unwrap();
            assert!(status.success());
        };
        zip("");
        assert_eq!(read(&path).unwrap().0, "有效正文\n");
        zip("<!DOCTYPE sample>");
        assert!(read(&path).is_err());
    }
}
