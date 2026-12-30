// Short-lived local helper. One request on stdin, one JSON response on stdout.
// Neither individual phrases nor imported file names go through argv or logs.
mod formats;
mod store;
use formats::{normalize, Row};
use serde_json::{json, Value};
use std::{
    collections::{hash_map::DefaultHasher, HashMap, HashSet},
    fs::{self, OpenOptions},
    hash::{Hash, Hasher},
    io::{self, Read},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use store::{groups, publish, same, Group};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().ok_or_else(|| format!("缺少参数 {k}").into())
}
fn row(v: &Value) -> Result<Row> {
    let f = u32::try_from(v["freq"].as_u64().ok_or("词频需要填写正整数")?)?;
    Ok(normalize(field(v, "py")?, field(v, "word")?, f)?)
}
fn display(r: &Row) -> Value {
    json!({"py":r.py,"word":r.word,"freq":r.freq})
}
fn identity(r: &Row) -> (String, &str) {
    (r.py.replace(' ', ""), &r.word)
}
fn identify(data: &[Row], hasher: &mut DefaultHasher) {
    for r in data {
        (&r.py, &r.word, r.freq).hash(hasher)
    }
}

fn import(req: &Value, root: &Path, mut all: Vec<Group>, id: &str, preview: bool) -> Result<Value> {
    let path = Path::new(field(req, "path")?);
    if !path.is_file() {
        return Err("无法读取所选文件，请重新选择。".into());
    }
    let src = formats::parse(path)?;
    let guessed = src
        .name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| path.file_stem().and_then(|s| s.to_str()))
        .unwrap_or("新词库")
        .trim();
    let at = if id == "new" {
        let name = req["name"].as_str().unwrap_or(guessed).trim();
        if !preview
            && (name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control))
        {
            return Err("请输入 1 到 100 个字符的词库名。".into());
        }
        if !preview && all.iter().any(|g| g.name == name) {
            return Err("该词库名已存在。请更名，或在导入目标中选择已有词库。".into());
        }
        all.push(Group::new(root, name));
        all.len() - 1
    } else {
        let i = locate(&all, id)?;
        all[i].load()?;
        i
    };
    let target = &mut all[at];
    let mut hash = DefaultHasher::new();
    (path, id, &src.format, src.skipped).hash(&mut hash);
    identify(&target.rows, &mut hash);
    identify(&src.rows, &mut hash);
    let token = format!("{:016x}", hash.finish());
    if !preview && field(req, "token")? != token {
        return Err("导入文件或目标词库已经变化，请重新预览。".into());
    }
    let mut unique = Vec::<Row>::new();
    let mut seen = HashMap::new();
    let mut duplicates = 0usize;
    for r in &src.rows {
        let key = identity(r);
        if let Some(&i) = seen.get(&key) {
            let old: &mut Row = &mut unique[i];
            old.freq = old.freq.max(r.freq);
            duplicates += 1;
        } else {
            seen.insert(key, unique.len());
            unique.push(r.clone());
        }
    }
    drop(seen);
    if unique.is_empty() {
        return Err("没有可导入的词条，请检查词库格式和拼音。".into());
    }
    let existing: HashMap<_, _> = target
        .rows
        .iter()
        .enumerate()
        .map(|(i, r)| (identity(r), i))
        .collect();
    let old: Vec<Option<usize>> = unique
        .iter()
        .map(|r| existing.get(&identity(r)).copied())
        .collect();
    drop(existing);
    let conflicts = old.iter().flatten().count();
    if preview {
        return Ok(
            json!({"ok":true,"id":id,"name":target.name,"format":src.format,"count":unique.len(),
            "skipped":src.skipped,"duplicates":duplicates,"conflicts":conflicts,"token":token,
            "rows":unique.iter().take(12).map(display).collect::<Vec<_>>() }),
        );
    }
    let policy = field(req, "policy")?;
    if !matches!(policy, "keep" | "higher" | "replace") {
        return Err("请选择同词冲突处理方式。".into());
    }
    let (mut added, mut updated) = (0, 0);
    for (r, pos) in unique.into_iter().zip(old) {
        if let Some(pos) = pos {
            let item = &mut target.rows[pos];
            if (policy == "replace" || (policy == "higher" && r.freq > item.freq)) && *item != r {
                *item = r;
                updated += 1;
            }
        } else {
            target.rows.push(r);
            added += 1;
        }
    }
    if added + updated > 0 {
        publish(root, &mut all, at, false)?;
    }
    Ok(
        json!({"ok":true,"id":all[at].id,"added":added,"updated":updated,
        "message":format!("新增 {added} 条，更新 {updated} 条，保留 {} 条。",conflicts-updated)}),
    )
}

fn locate(all: &[Group], id: &str) -> Result<usize> {
    all.iter()
        .position(|g| g.id == id)
        .ok_or_else(|| "词库已变更，请刷新后再试。".into())
}
fn handle(root: &Path, req: Value) -> Result<Value> {
    let op = field(&req, "op")?;
    let id = req["id"].as_str().unwrap_or("personal");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(root.join("Lexicons"))?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(root.join(".lexicon.lock"))?;
    lock.lock()?;
    let mut all = groups(root)?;
    if op == "list" {
        let i = locate(&all, id).unwrap_or(0);
        all[i].load()?;
        let q = req["q"].as_str().unwrap_or("").trim().to_lowercase();
        let py = q.replace(' ', "").replace('ü', "v");
        let offset = req["offset"].as_u64().unwrap_or(0) as usize;
        let limit = req["limit"].as_u64().unwrap_or(100).clamp(1, 250) as usize;
        let mut items = vec![];
        let mut total = 0;
        for r in &all[i].rows {
            if q.is_empty()
                || r.word.to_lowercase().contains(&q)
                || r.py.replace(' ', "").contains(&py)
            {
                if total >= offset && items.len() < limit {
                    items.push(display(r))
                }
                total += 1;
            }
        }
        return Ok(json!({"ok":true,"id":all[i].id,"total":total,"rows":items,
            "groups":all.iter().map(Group::info).collect::<Vec<_>>() }));
    }
    if id == "selected" && op != "export" {
        return Err("选词记录由输入法维护，可以导出后合并到个人词库。".into());
    }
    if matches!(op, "preview" | "import") {
        return import(&req, root, all, id, op == "preview");
    }
    let i = locate(&all, id)?;
    let group = &mut all[i];
    group.load()?;
    let mut result_id = id;
    let message = match op {
        "export" => {
            group.export(root, Path::new(field(&req, "path")?))?;
            return Ok(
                json!({"ok":true,"id":id,"count":group.rows.len(),"message":format!("已导出 {} 条词条。",group.rows.len())}),
            );
        }
        "toggle" if id != "personal" => {
            group.enabled = req["enabled"].as_bool().ok_or("需要指定是否启用")?;
            if group.enabled {
                "已启用词库。"
            } else {
                "已停用词库。"
            }
        }
        "remove" if id != "personal" => {
            result_id = "personal";
            "已移除词库。"
        }
        "put" => {
            let new = row(&req["row"])?;
            let index = if req["old"].is_null() {
                None
            } else {
                let old = row(&req["old"])?;
                Some(
                    group
                        .rows
                        .iter()
                        .position(|r| *r == old)
                        .ok_or("原词条已变更，请刷新后重试。")?,
                )
            };
            if group
                .rows
                .iter()
                .enumerate()
                .any(|(j, r)| Some(j) != index && same(r, &new))
            {
                return Err("已存在相同拼音和词条，可直接编辑原词条的词频。".into());
            }
            if let Some(j) = index {
                group.rows[j] = new;
            } else {
                group.rows.push(new);
            }
            "词条已保存。"
        }
        "delete" => {
            let list = req["rows"].as_array().ok_or("请先选择词条")?;
            let mut keys = HashSet::new();
            for v in list {
                let r = row(v)?;
                keys.insert((r.py, r.word, r.freq));
            }
            if keys.is_empty() {
                return Err("请先选择词条。".into());
            }
            let count = group.rows.len();
            group
                .rows
                .retain(|r| !keys.contains(&(r.py.clone(), r.word.clone(), r.freq)));
            if count - group.rows.len() != keys.len() {
                return Err("选中的词条已变更，请刷新后重试。".into());
            }
            "已删除选中词条。"
        }
        _ => return Err("当前词库不支持此操作。".into()),
    };
    publish(root, &mut all, i, op == "remove")?;
    Ok(json!({"ok":true,"id":result_id,"message":message}))
}

fn request() -> Result<Value> {
    let path = PathBuf::from(std::env::args_os().nth(1).ok_or("缺少词库目录")?);
    let req = serde_json::from_reader(io::stdin().lock().take(1024 * 1024))?;
    handle(&path, req)
}

fn main() {
    let reply = match request() {
        Ok(v) => v,
        Err(e) => json!({"ok":false,"error":e.to_string()}),
    };
    println!("{reply}");
}

#[cfg(test)]
mod tests;
