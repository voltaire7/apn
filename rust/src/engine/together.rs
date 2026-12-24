// What the check's paths read together. A mistake no one choice makes is made
// where code reads values, each of a kind its own choices decide: a + b, a an
// Int one way of one condition and b a String one way of another. So each
// value computed is recorded, by its code, with what it was and what it was
// made from, down to the choices; and where some code has not met a value of a
// kind it was elsewhere beside the others it reads, the next path takes the
// choices that make them so. Paths then grow with what is read together, not
// with every choice a function has.
use super::{Choice, FastMap, FastSet, V};
use std::rc::Rc;

// Where a value is made: its code (and CODE), or a choice (Choice::at).
type Place = (usize, usize);
const CODE: usize = usize::MAX;
// A value read: where it is made and of what kind it was, a choice's the way
// taken.
type Read = (Place, Rc<str>);

// The code being computed, and what it read.
#[derive(Default)]
pub(super) struct Frame {
    read: Vec<Read>,
}
impl Frame {
    fn reads(&mut self, r: Read) {
        if !self.read.contains(&r) {
            self.read.push(r);
        }
    }
}
// What code read on a path, and that path.
struct Met {
    code: usize,
    values: Vec<Read>,
    path: Rc<Vec<Choice>>,
}
#[derive(Default)]
pub(super) struct Together {
    frame: Frame,
    // This path's: the values made, by where they are; each with what it was
    // made from; and what each code read.
    made: FastMap<usize, Read>,
    from: Vec<(Read, Vec<Read>)>,
    reads: Vec<(usize, Vec<Read>)>,
    // Every path's: each kind a value was, with what made it so, each way
    // once; and what each code read, once each.
    kinds: FastMap<Place, Vec<(Rc<str>, Vec<Vec<Read>>)>>,
    met: Vec<Met>,
    known: FastSet<(usize, Vec<Read>)>,
    // What a path was planned for.
    asked: FastSet<(usize, Vec<Read>)>,
    // Which place was met first: their order, the same each time a program is
    // checked, as where they are in memory is not.
    order: FastMap<Place, usize>,
    // The ways the next path is to take.
    pub(super) wanted: FastMap<Place, usize>,
}
// How many ways to make a value of a kind are kept, and how many steps
// finding some that agree may take.
const WAYS: usize = 16;
const TRIES: usize = 500;

impl Together {
    pub(super) fn enter(&mut self) -> Frame {
        std::mem::take(&mut self.frame)
    }
    // Whether the code being computed depends on a choice.
    pub(super) fn depends(&self) -> bool {
        !self.frame.read.is_empty()
    }
    // What was computed. (name: whether its code is a name alone, which gives
    // the value named, where that is made; v: none where the code around does
    // not read it; kind: none where what it is is not known.)
    pub(super) fn leave(&mut self, outer: Frame, code: usize, name: bool, v: Option<&V>, kind: Option<String>) {
        let mine = std::mem::replace(&mut self.frame, outer);
        let made = match (mine.read.as_slice(), kind) {
            ([], _) => return,
            ([one], Some(_)) if name => one.clone(),
            (_, Some(kind)) => ((code, CODE), kind.into()),
            (_, None) => {
                if v.is_some() {
                    mine.read.iter().for_each(|r| self.frame.reads(r.clone()));
                }
                return self.reads.push((code, mine.read));
            }
        };
        if let Some(v) = v {
            self.frame.reads(made.clone());
            self.made.insert(Rc::as_ptr(v) as *const u8 as usize, made.clone());
        }
        if !name {
            self.from.push((made, mine.read.clone()));
            self.reads.push((code, mine.read));
        }
    }
    // A value computed before, read again.
    pub(super) fn read(&mut self, v: &V) {
        if self.made.is_empty() {
            return;
        }
        if let Some(made) = self.made.get(&(Rc::as_ptr(v) as *const u8 as usize)) {
            self.frame.reads(made.clone());
        }
    }
    // A choice the path makes, or made before: what a fact it taught tells.
    pub(super) fn chose(&mut self, at: Place, way: usize) {
        self.frame.reads((at, way.to_string().into()));
    }
    // A path run: what it met is kept. Whether it was one wanted here.
    pub(super) fn learn(&mut self, path: &Rc<Vec<Choice>>) -> bool {
        let top = self.enter();
        self.reads.push((0, top.read));
        self.made.clear();
        let choices = path.iter().map(|c| ((c.at, c.chosen.to_string().into()), vec![]));
        for ((at, kind), from) in choices.chain(std::mem::take(&mut self.from)) {
            let kinds = self.kinds.entry(at).or_default();
            let n = kinds.iter().position(|(k, _)| *k == kind).unwrap_or(kinds.len());
            if n == kinds.len() {
                kinds.push((kind, vec![]));
            }
            let ways = &mut kinds[n].1;
            if ways.len() < WAYS && !ways.contains(&from) {
                ways.push(from);
            }
        }
        for (code, mut values) in std::mem::take(&mut self.reads) {
            for (at, _) in &values {
                let next = self.order.len();
                self.order.entry(*at).or_insert(next);
            }
            values.sort_by_key(|(at, _)| self.order[at]);
            if !values.is_empty() && self.known.insert((code, values.clone())) {
                self.met.push(Met { code, values, path: path.clone() });
            }
        }
        !std::mem::take(&mut self.wanted).is_empty()
    }
    // Plans a path on which some code reads a value of a kind it has not met
    // beside the others it reads: none for a pair of them first.
    pub(super) fn want(&mut self) -> bool {
        // (Only what is of several kinds tells one reading from another.)
        let several = |values: &[Read]| -> Vec<Read> {
            values.iter().filter(|(at, _)| self.kinds.get(at).is_some_and(|k| k.len() > 1)).cloned().collect()
        };
        let reads: Vec<(usize, Vec<Read>)> = self.met.iter().map(|m| (m.code, several(&m.values))).collect();
        let whole: FastSet<&(usize, Vec<Read>)> = reads.iter().collect();
        let mut pairs: FastSet<(usize, &Read, &Read)> = Default::default();
        for (code, values) in &reads {
            for (i, a) in values.iter().enumerate() {
                pairs.extend(values[i + 1..].iter().map(|b| (*code, a, b)));
            }
        }
        let mut found = None;
        'search: for ((code, values), met) in reads.iter().zip(&self.met) {
            for (i, (at, kind)) in values.iter().enumerate() {
                for (other, _) in self.kinds[at].iter().filter(|(k, _)| k != kind) {
                    let mut next = values.clone();
                    next[i].1 = other.clone();
                    let key = (*code, next);
                    if whole.contains(&key) || self.asked.contains(&key) {
                        continue;
                    }
                    let mine = &key.1[i];
                    let new = key.1.iter().enumerate().any(|(j, v)| j != i && !pairs.contains(&if j < i { (*code, v, mine) } else { (*code, mine, v) }));
                    if !new && found.is_some() {
                        continue;
                    }
                    let mut is = vec![];
                    if self.agree(key.1.clone(), &mut is, &mut 0) {
                        found = Some((key, met.path.clone(), is));
                        if new {
                            break 'search;
                        }
                    }
                }
            }
        }
        let Some((key, path, is)) = found else { return false };
        self.asked.insert(key);
        let choices = is.iter().filter(|(at, _)| at.1 != CODE).map(|(at, way)| (*at, way.parse().unwrap_or(0)));
        self.wanted = path.iter().map(|c| (c.at, c.chosen)).chain(choices).collect();
        true
    }
    // Finds what each place is (is) for values to be of these kinds, from what
    // made them so before, down to the choices, none of two kinds.
    fn agree(&self, mut values: Vec<Read>, is: &mut Vec<Read>, tries: &mut usize) -> bool {
        let held = is.len();
        while let Some((at, kind)) = values.pop() {
            if let Some((_, k)) = is.iter().find(|(p, _)| *p == at) {
                if *k == kind {
                    continue;
                }
                is.truncate(held);
                return false;
            }
            is.push((at, kind.clone()));
            if at.1 != CODE {
                continue;
            }
            let from = self.kinds[&at].iter().find(|(k, _)| *k == kind).map_or(&[][..], |(_, from)| from);
            let agreed = from.iter().any(|from| {
                *tries += 1;
                let apart = from.iter().any(|(p, k)| is.iter().chain(&values).any(|(q, other)| p == q && k != other));
                *tries < TRIES && !apart && self.agree(values.iter().chain(from).cloned().collect(), is, tries)
            });
            if !agreed {
                is.truncate(held);
            }
            return agreed;
        }
        true
    }
}
