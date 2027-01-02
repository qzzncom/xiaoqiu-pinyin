// No inference or model loading on the InputMethodKit thread. Each worker owns
// a separate model and cache. The version belongs to one composition only.
use crate::{
    decoder::{glossary_scores, Beam, Choice},
    dictionary::{Dictionary, Unit},
    model::Scorer,
    writing::{CompositionModel, WritingModels},
};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicU64, AtomicU8, Ordering::*},
        mpsc::{channel, Sender},
        Arc,
    },
    thread,
    time::Duration,
};

pub struct Job {
    pub writing: CompositionModel,
    pub version: u64,
    pub active: Arc<AtomicU64>,
    pub ctx: String,
    pub units: Vec<Unit>,
    pub pool: Vec<Choice>,
    pub reply: Sender<Prediction>,
}
pub struct Prediction {
    pub version: u64,
    pub gpu: bool,
    pub scores: Vec<(String, f32)>,
}
impl Job {
    fn stale(&self) -> bool {
        self.active.load(Acquire) != self.version
    }
}

enum Work {
    Predict(Arc<Job>),
    Review(Box<crate::review::ReviewJob>),
}
impl Work {
    fn stale(&self) -> bool {
        match self {
            Self::Predict(job) => job.stale(),
            Self::Review(job) => job.stale(),
        }
    }
}
pub struct Worker {
    tx: Sender<Work>,
    phase: Arc<AtomicU8>,
    pub count: Arc<AtomicU64>,
}
impl Worker {
    pub fn send(&self, job: Arc<Job>) {
        let _ = self.tx.send(Work::Predict(job));
    }
    pub fn review(&self, job: crate::review::ReviewJob) {
        let _ = self.tx.send(Work::Review(Box::new(job)));
    }
    pub fn label(&self) -> &'static str {
        match self.phase.load(Relaxed) {
            0 => "预热中",
            1 => "就绪",
            2 => "待机",
            _ => "不可用",
        }
    }
    pub(crate) fn start(
        gpu: bool,
        models: &Path,
        dict: Arc<Dictionary>,
        writing: Arc<WritingModels>,
    ) -> Self {
        let models = models.to_owned();
        let (tx, rx) = channel::<Work>();
        let worker = Self {
            tx,
            phase: Arc::new(AtomicU8::new(if gpu { 2 } else { 0 })),
            count: Arc::new(AtomicU64::new(0)),
        };
        let state = worker.phase.clone();
        let done = worker.count.clone();
        let _ = thread::Builder::new()
            .name(if gpu { "Xiaoqiu-GPU" } else { "Xiaoqiu-ANE" }.to_string())
            .spawn(move || {
                let mut beam = Beam::default();
                let load = || {
                    state.store(0, Release);
                    match Scorer::load(&models, gpu) {
                        Ok(model) => {
                            state.store(1, Release);
                            Some(model)
                        }
                        Err(e) => {
                            eprintln!("Xiaoqiu Core ML: {e}");
                            state.store(3, Release);
                            None
                        }
                    }
                };
                let mut scorer = if gpu { None } else { load() };
                if !gpu && scorer.is_none() {
                    return;
                }
                loop {
                    let job = match rx.recv_timeout(Duration::from_secs(180)) {
                        Ok(j) => j,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            beam = Beam::default();
                            if gpu {
                                scorer = None;
                                state.store(2, Release);
                            }
                            continue;
                        }
                        Err(_) => return,
                    };
                    if job.stale() {
                        continue;
                    }
                    if scorer.is_none() {
                        scorer = load();
                    }
                    let Some(model) = scorer.as_mut() else { return };
                    if job.stale() {
                        continue;
                    }
                    let head = match &job {
                        Work::Predict(p) => p.writing.get_or_init(|| writing.current()).clone(),
                        Work::Review(_) => writing.current(),
                    };
                    if model.set_head(head) {
                        // Beam history also contains scores from the previous
                        // model, even for completely identical input.
                        beam = Beam::default();
                    }
                    if job.stale() {
                        continue;
                    }
                    let job = match job {
                        Work::Predict(p) => p,
                        Work::Review(job) => {
                            job.run(model, &dict);
                            continue;
                        }
                    };
                    let result = if gpu {
                        // Separate queue for whole-sentence rescoring. One request
                        // per version. Never block the fast beam on a GPU result.
                        glossary_scores(model, &job.ctx, &job.pool, &job.units)
                    } else {
                        beam.predict(model, &dict, &job.ctx, &job.units, || job.stale())
                    };
                    match result {
                        Ok(scores) if !job.stale() && !scores.is_empty() => {
                            state.store(1, Release);
                            done.fetch_add(1, Relaxed);
                            let _ = job.reply.send(Prediction {
                                version: job.version,
                                gpu,
                                scores,
                            });
                        }
                        Err(_) => {
                            beam = Beam::default();
                            state.store(3, Release);
                        }
                        _ => (),
                    }
                }
            });
        worker
    }
}
