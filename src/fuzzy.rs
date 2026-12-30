// Bit order is shared with the macOS preference panel. Generate alternate
// spellings *from* valid dictionary syllables, including e.g. zhuang -> zuang.
// No letter in the user's composition is rewritten.
use std::{collections::HashMap, sync::Arc};

pub(crate) type Variants = Vec<(String, u8)>;
pub(crate) type Index = HashMap<String, Variants>;

const INITIALS: [(&str, &str); 3] = [("z", "zh"), ("c", "ch"), ("s", "sh")];
const FINALS: [(&str, &str); 5] = [
    ("an", "ang"),
    ("en", "eng"),
    ("in", "ing"),
    ("ian", "iang"),
    ("uan", "uang"),
];

pub(crate) fn index(table: &[String]) -> Index {
    let mut result = Index::new();
    for syllable in table {
        let mut forms = vec![(syllable.clone(), 0u8)];
        for (i, (a, b)) in INITIALS.iter().enumerate() {
            let swapped = syllable
                .strip_prefix(b)
                .map(|s| format!("{a}{s}"))
                .or_else(|| syllable.strip_prefix(a).map(|s| format!("{b}{s}")));
            if let Some(other) = swapped {
                forms.push((other, 1 << i));
                break;
            }
        }
        // Match the longest final first. "an/ang" must not also enable
        // "ian/iang" or "uan/uang".
        for (i, (a, b)) in FINALS.iter().enumerate().rev() {
            let (from, to) = if syllable.ends_with(b) {
                (b, a)
            } else if syllable.ends_with(a) {
                (a, b)
            } else {
                continue;
            };
            for j in 0..forms.len() {
                let (form, bits) = &forms[j];
                let prefix = &form[..form.len() - from.len()];
                forms.push((format!("{prefix}{to}"), bits | (1 << (i + 3))));
            }
            break;
        }
        for (typed, bits) in forms.into_iter().skip(1) {
            result
                .entry(typed)
                .or_default()
                .push((syllable.clone(), bits));
        }
    }
    result
}

pub(crate) fn variants(index: &Index, typed: &str, mask: u8) -> Option<Arc<Variants>> {
    let allowed = index
        .get(typed)?
        .iter()
        .filter(|(_, bits)| bits & mask == *bits)
        .cloned()
        .collect::<Variants>();
    (!allowed.is_empty()).then(|| Arc::new(allowed))
}
