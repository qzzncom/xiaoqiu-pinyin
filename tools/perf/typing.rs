//! Standalone Rust input-engine benchmark. Build this as a [[bin]] in an
//! isolated copy of the crate. Usage: typing RESOURCES PROFILE ROUNDS KEY_MS
//! full|light IDLE_MS. Stdout is JSONL. PROFILE must be empty and disposable.
//! This exercises actual Session key, poll and punctuation paths without an
//! IMK client. No edits to the production source or extra scheduling delays.
#![allow(dead_code)]
use serde_json::json;
use std::{
    path::Path,
    thread::sleep,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use xiaoqiu::{head, model};
#[path = "../../src/writing.rs"]
mod writing;
// Compile the engine and its crate-private reading metadata together.
#[path = "../../src/clef.rs"]
mod clef;
#[path = "../../src/decoder.rs"]
mod decoder;
#[path = "../../src/dictionary.rs"]
mod dictionary;
#[path = "../../src/fuzzy.rs"]
mod fuzzy;
#[path = "../../src/personal.rs"]
mod personal;
#[path = "../../src/review.rs"]
mod review;
#[path = "../../src/scheduler.rs"]
mod worker;

// Count dispatches on the typing thread. Worker completion counters alone
// can include a previous version finishing while the next key is in flight.
mod scheduler {
    use super::{dictionary::Dictionary, worker, writing::WritingModels};
    use std::{
        ops::Deref,
        path::Path,
        sync::{
            atomic::{AtomicU64, Ordering},
            Arc,
        },
    };
    pub use worker::{Job, Prediction};

    pub struct Worker {
        inner: worker::Worker,
        sent: AtomicU64,
    }
    impl Worker {
        pub(crate) fn start(
            gpu: bool,
            models: &Path,
            dict: Arc<Dictionary>,
            writing: Arc<WritingModels>,
        ) -> Self {
            Self {
                inner: worker::Worker::start(gpu, models, dict, writing),
                sent: AtomicU64::new(0),
            }
        }
        pub fn send(&self, job: Arc<Job>) {
            self.sent.fetch_add(1, Ordering::Relaxed);
            self.inner.send(job);
        }
        pub fn sent(&self) -> u64 {
            self.sent.load(Ordering::Relaxed)
        }
    }
    impl Deref for Worker {
        type Target = worker::Worker;
        fn deref(&self) -> &Self::Target {
            &self.inner
        }
    }
}

mod engine {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/engine.rs"));
    impl Session {
        fn sent(&self) -> [u64; 2] {
            [self.rt.ane.sent(), self.rt.gpu.sent()]
        }
        // Session::poll first filters stale messages by generation and merges
        // the scores. These fields are cleared for each new key.
        pub fn results(&self) -> [bool; 2] {
            [!self.pred.is_empty(), !self.rescored.is_empty()]
        }
        pub fn dispatch(&self) -> [u64; 2] {
            self.sent()
        }
        pub fn history_text(&self) -> &str {
            &self.history
        }
    }
}
use engine::{Runtime, Session};

fn now_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_micros() as u64
}
fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

// The last field retains the immediately preceding natural commit as context.
// This is a regression set, not a population-wide accuracy estimate.
const CASES: &[(&str, &str, &str, bool)] = &[
    ("full", "nihao", "你好", false),
    ("full", "xi'an", "西安", false),
    ("full", "nvhai", "女孩", false),
    ("short", "jttqhh", "今天天气很好", false),
    ("mixed", "wjtbxiangqushangxue", "我今天不想去上学", false),
    ("short", "wjtbxqsb", "我今天不想去上班", false),
    ("full", "woxiangqubeijing", "我想去北京", false),
    ("short", "wmtyqcs", "我明天要去长沙", false),
    ("context", "gtpyjmhl", "高铁票已经买好了", true),
    ("full", "chongqing", "重庆", false),
    (
        "full",
        "wojintianbuxiangqushangxue",
        "我今天不想去上学",
        false,
    ),
    ("full", "xiaoqiupinyinshurufa", "小秋拼音输入法", false),
    ("short", "wjtbxqsx", "我今天不想去上学", false),
    ("short", "wmjtyqqcf", "我们今天一起去吃饭", false),
    ("full", "zhonghuarenmingongheguo", "中华人民共和国", false),
    ("short", "wmyqqcs", "我们一起去超市", false),
    ("mixed", "wxqyuelushankk", "我想去岳麓山看看", true),
    ("context", "gtpyjmhl", "高铁票已经买好了", true),
    ("short", "rgnmtxwysjdh", "如果你明天下午有时间的话", false),
    ("context", "wmkyyqqkycdy", "我们可以一起去看一场电影", true),
    ("context", "rhzqcf", "然后再去吃饭", true),
    (
        "long",
        "szhlwhrgznjsdbdfz",
        "随着互联网和人工智能技术的不断发展",
        false,
    ),
    (
        "context",
        "wmdgzhshfszzfszjddbh",
        "我们的工作和生活方式正在发生着巨大的变化",
        true,
    ),
    (
        "context",
        "ylyddrkssyrgznltggzxl",
        "越来越多的人开始使用人工智能来提高工作效率",
        true,
    ),
    (
        "long",
        "rgnmtxwysjdhwmkyyqqkycdyrhzqcf",
        "如果你明天下午有时间的话我们可以一起去看一场电影然后再去吃饭",
        false,
    ),
];

fn measure(s: &mut Session, round: usize, index: usize, interval: Duration, comma: bool) {
    let (kind, keys, gold, retain) = CASES[index];
    if !retain {
        s.reset(false);
    }
    let left = s.history_text().to_owned();
    let mut sync = Vec::with_capacity(keys.len());
    let mut pending = [false; 2];
    let mut ready = [None; 2];
    let mut view = serde_json::Value::Null;
    let mut last = Instant::now();
    let start_us = now_us();
    for i in 0..keys.len() {
        if i > 0 {
            while let Some(rem) = interval.checked_sub(last.elapsed()) {
                sleep(rem.min(Duration::from_millis(4)));
                s.poll();
            }
        }
        let begin = s.dispatch();
        let key = &keys[i..i + 1];
        last = Instant::now();
        view = s.key(0, key, 0);
        sync.push(ms(last.elapsed()));
        assert_eq!(view["handled"], true, "{keys} at {i}");
        let end = s.dispatch();
        pending = [end[0] != begin[0], end[1] != begin[1]];
    }
    let requested = pending;
    let cap = if round == 0 {
        Duration::from_secs(60)
    } else {
        Duration::from_secs(3)
    };
    let mut merged = 0;
    let mut final_ms = *sync.last().unwrap();
    while pending[0] || pending[1] {
        if let Some(v) = s.poll() {
            final_ms = ms(last.elapsed());
            view = v;
            merged += 1;
            let done = s.results();
            for j in 0..2 {
                if pending[j] && done[j] {
                    pending[j] = false;
                    ready[j] = Some(final_ms);
                }
            }
        }
        if !pending[0] && !pending[1] {
            break;
        }
        if last.elapsed() >= cap {
            break;
        }
        sleep(Duration::from_micros(300));
    }
    let timed_out = pending[0] || pending[1];
    let final_ms = (!timed_out).then_some(final_ms);
    let items = view["items"].as_array().unwrap();
    let rank = items.iter().position(|t| t == gold).map(|i| i + 1);
    let before_commit = Instant::now();
    let out = if comma {
        s.key(43, ",", 0)
    } else {
        s.key(47, ".", 0)
    };
    let commit_ms = ms(before_commit.elapsed());
    println!(
        "{}",
        json!({
            "event":"case","start_us":start_us,"end_us":now_us(),"round":round,"index":index,
            "kind":kind,"keys":keys,"gold":gold,"left":left,"items":items,"rank":rank,
            "commit":out["commit"],"commit_ms":commit_ms,"sync_ms":sync,"merged":merged,
            "request":requested,"ane_ms":ready[0],"gpu_ms":ready[1],"final_ms":final_ms,
            "pending":pending,"timeout":timed_out,
        })
    );
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    assert_eq!(
        args.len(),
        7,
        "typing RESOURCES PROFILE ROUNDS KEY_MS full|light IDLE_MS"
    );
    let rounds = args[3].parse::<usize>().unwrap();
    let step = args[4].parse::<u64>().unwrap();
    let count = match args[5].as_str() {
        "light" => 10,
        "full" => CASES.len(),
        _ => panic!("full|light"),
    };
    let idle = args[6].parse::<u64>().unwrap();
    assert!(rounds > 0);
    let profile = Path::new(&args[2]);
    assert!(
        profile.read_dir().unwrap().next().is_none(),
        "need an empty profile"
    );
    if let Some(file) = std::env::var_os("XIAOQIU_BENCH_HEAD") {
        let dir = profile.join("Training");
        let name = "c6904e09-5875-4ab1-9411-3a7f06b29953.xqhead";
        std::fs::create_dir(&dir).unwrap();
        head::Head::load(Path::new(&file))
            .expect("invalid benchmark model")
            .save(&dir.join(name))
            .unwrap();
        std::fs::write(dir.join(writing::SELECTOR), name).unwrap();
    }
    if let Some(index) = std::env::var_os("XIAOQIU_BENCH_INDEX") {
        std::fs::write(profile.join("phrases.tsv"), "").unwrap();
        std::fs::copy(index, profile.join("lexicon.bin")).expect("copy benchmark index");
    }
    let begin = Instant::now();
    println!(
        "{}",
        json!({"event":"start","epoch_us":now_us(),"version":env!("CARGO_PKG_VERSION"),
        "rounds":rounds,"step_ms":step,"workload":args[5],"idle_ms":idle,"cases":count})
    );
    let rt = Runtime::new(Path::new(&args[1]), profile).unwrap();
    let mut s = Session::new(rt.clone());
    measure(&mut s, 0, 12, Duration::ZERO, false);
    s.reset(false);
    println!(
        "{}",
        json!({"event":"ready","epoch_us":now_us(),"cold_ms":ms(begin.elapsed()),"status":rt.status()})
    );
    let gap = Duration::from_millis(step);
    for round in 1..=rounds {
        for i in 0..count {
            let comma = matches!(i, 18 | 19 | 21 | 22);
            measure(&mut s, round, i, gap, comma);
            if i + 1 < count || round < rounds {
                sleep(gap);
            }
        }
        println!(
            "{}",
            json!({"event":"round_end","round":round,"epoch_us":now_us()})
        );
    }
    sleep(Duration::from_millis(idle));
    println!(
        "{}",
        json!({"event":"end","epoch_us":now_us(),"status":rt.status()})
    );
}
