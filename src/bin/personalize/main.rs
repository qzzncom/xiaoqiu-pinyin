//! Offline training, evaluation and explicit management of personal models.
mod corpus;
mod manage;
mod reading;
mod train;

use head::Head;
use reading::Readings;
use serde_json::{json, Value};
use std::{
    env,
    io::{self, Read},
    path::{Path, PathBuf},
};
use xiaoqiu::{head, model::Scorer};

fn open(resources: &Path) -> Result<(Scorer, Readings), String> {
    let model = Scorer::load(&resources.join("model"), false)
        .map_err(|_| "无法加载小秋内置的 Nova v1 模型")?;
    let readings = Readings::load(resources, &model)?;
    Ok((model, readings))
}
fn fit(resources: &Path, out: &Path, files: &[PathBuf]) -> Result<Value, String> {
    if out.try_exists().unwrap_or(true) {
        return Err("请指定新的权重文件，已有文件不会被覆盖".into());
    }
    let data = corpus::prepare(files, 24_000)?;
    let (mut model, readings) = open(resources)?;
    let rows = readings.choose(&data.train)?;
    let samples = train::Samples::collect(&mut model, &readings, &rows, &data.train, false)?;
    let n = samples.len();
    if n < 256 {
        return Err("模型可识别的训练汉字不足 256 个".into());
    }
    let head = train::fit(rows, samples);
    let valid = train::Samples::collect(&mut model, &readings, &head.chars, &data.valid, true)?;
    if valid.len() < 64 {
        return Err("模型可识别的独立验证汉字不足 64 个".into());
    }
    let score = train::evaluate(&head, &valid);
    if !score.nll.iter().all(|v| v.is_finite()) {
        return Err("模型验证未通过，未保存".into());
    }
    let recommended = valid.len() >= 128
        && score.eligible >= 50
        && score.nll[1] < score.nll[0]
        && score.losses < score.wins;
    head.save(out)?;
    Ok(
        json!({"documents":data.documents,"train_chars":n,"valid_chars":valid.len(),"duplicates":data.duplicates,"skipped":data.skipped,
         "rows":head.chars.len(),"epochs":train::EPOCHS,"base_nll":score.nll[0],"personal_nll":score.nll[1],
         "base_top1":score.top1[0],"personal_top1":score.top1[1],"eligible":score.eligible,"wins":score.wins,
         "losses":score.losses,"recommended":recommended,"truncated":data.truncated}),
    )
}

fn evaluate(
    model: &mut Scorer,
    readings: &Readings,
    head: &Head,
    path: &Path,
) -> Result<Value, String> {
    let bad = "测试文件应按上文、拼音、目标单字分三列，以制表符分隔";
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|f| f.take((1 << 20) + 1).read_to_string(&mut text))
        .map_err(|_| bad)?;
    if text.len() > 1 << 20 {
        return Err("测试文件超过 1 MiB".into());
    }
    let mut stats = [[0usize; 7]; 2];
    let mut group = 0;
    for line in text.lines().filter(|s| !s.trim().is_empty()) {
        if line.starts_with('#') {
            group = usize::from(line.contains("general"));
            continue;
        }
        let fields: Vec<_> = line.split('\t').collect();
        if fields.len() != 3 || fields[2].chars().count() != 1 {
            return Err(bad.into());
        }
        let expected = fields[2].chars().next().unwrap();
        let result = readings.rank(model, head, fields[0], fields[1])?;
        let [base, personal] =
            result.map(|v| v.iter().position(|&c| c == expected).unwrap_or(usize::MAX));
        let s = &mut stats[group];
        s[0] += 1;
        s[1] += usize::from(base == 0);
        s[2] += usize::from(personal == 0);
        s[3] += usize::from(base < 5);
        s[4] += usize::from(personal < 5);
        s[5] += usize::from(base > personal);
        s[6] += usize::from(base < personal);
    }
    let summary = |s: [usize; 7]| json!({"total":s[0],"base_top1_hits":s[1],"personal_top1_hits":s[2],"base_top5_hits":s[3],"personal_top5_hits":s[4],"improved":s[5],"regressed":s[6]});
    Ok(json!({"domain":summary(stats[0]),"general":summary(stats[1])}))
}

fn run() -> Result<Value, String> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let opt = |i| args.get(i).and_then(|a: &PathBuf| a.to_str()).unwrap_or("");
    if matches!(opt(0), "list" | "enable" | "disable" | "delete") {
        return manage::command(&args);
    }
    let usage = "请选择文稿训练，或打开已有的个人模型进行对比";
    if opt(1) != "--resources" || args.len() < 5 {
        return Err(usage.into());
    }
    if opt(0) == "train" && opt(3) == "--out" && opt(5) == "--" {
        return fit(&args[2], &args[4], &args[6..]);
    }
    if opt(3) != "--head" {
        return Err(usage.into());
    }
    let head = Head::load(&args[4])?;
    let (mut model, readings) = open(&args[2])?;
    if head.chars.iter().any(|&c| !model.known(c)) {
        return Err("权重与当前模型不兼容".into());
    }
    match opt(0) {
        "probe" if args.len() == 5 => {
            let bad = "请输入上文和一个全拼音节";
            let val: Value = serde_json::from_reader(io::stdin().take(4096)).map_err(|_| bad)?;
            let ctx = val["context"].as_str().ok_or(bad)?;
            let py = val["pinyin"]
                .as_str()
                .ok_or(bad)?
                .trim()
                .to_ascii_lowercase();
            let [mut base, mut personal] = readings.rank(&mut model, &head, ctx, &py)?;
            base.truncate(5);
            personal.truncate(5);
            Ok(json!({"base":base,"personal":personal}))
        }
        "evaluate" if args.len() == 7 && opt(5) == "--probes" => {
            evaluate(&mut model, &readings, &head, &args[6])
        }
        _ => Err(usage.into()),
    }
}
fn main() {
    match run() {
        Ok(v) => println!("{v}"),
        Err(e) => {
            println!("{}", json!({"error":e}));
            std::process::exit(1);
        }
    }
}
