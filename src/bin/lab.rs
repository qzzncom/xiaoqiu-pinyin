use xiaoqiu::{
    decoder::{decode, glossary_scores, Beam},
    dictionary::Dictionary,
    model::Scorer,
};
fn main() {
    let d = Dictionary::load(".cache/resources/dict.bin".as_ref()).unwrap();
    let mut m = Scorer::load("assets/model".as_ref(), false).unwrap();
    let mut b = Beam::default();
    for raw in std::env::args().skip(1) {
        let x = decode(&d, &raw);
        let t = std::time::Instant::now();
        let scores = b.predict(&mut m, &d, "", &x.units, || false).unwrap();
        let mut lm =
            glossary_scores(&mut m, "", &x.full[..x.full.len().min(24)], &x.units).unwrap();
        lm.sort_by(|a, b| b.1.total_cmp(&a.1));
        println!(
            "{} {:?} {:?}\nCPU {:?}\nBeam {:?}\nLM {:?}",
            raw,
            x.units.iter().map(|u| &u.py).collect::<Vec<_>>(),
            t.elapsed(),
            x.full.iter().take(3).map(|c| &c.text).collect::<Vec<_>>(),
            &scores[..scores.len().min(4)],
            &lm[..lm.len().min(3)]
        );
    }
}
