//! A lazy inverted index over blocks of tasks in board order. Each bit
//! represents one task. Hash collisions only add candidates: the original
//! text is always checked before a hit is returned.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::OnceLock;

use regex::Regex;
use regex_syntax::hir::{ClassUnicode, ClassUnicodeRange};

use crate::domain::model::Task;

pub(super) const WIDTH: usize = u128::BITS as usize;
const SLOTS: usize = 4096;

#[derive(Clone, Debug)]
pub(in crate::domain) struct PaletteIndex {
    blocks: Arc<Vec<Arc<Indexed>>>,
}

// Exact titles must be considered across the board before page one.
// Keep their index independent of the much larger row and text index.
#[derive(Debug, Default)]
struct Indexed {
    titles: OnceLock<BTreeMap<String, u128>>,
    fields: OnceLock<Block>,
}

impl PaletteIndex {
    pub(in crate::domain) fn new(len: usize) -> Self {
        Self { blocks: Arc::new((0..len.div_ceil(WIDTH)).map(|_| Arc::default()).collect()) }
    }

    /// The other blocks, including their lazy initialisation, stay shared
    /// with readers still searching the previous snapshot.
    pub(in crate::domain) fn changed(&mut self, place: usize) {
        let blocks = Arc::make_mut(&mut self.blocks);
        let at = place / WIDTH;
        if at == blocks.len() {
            blocks.push(Arc::default());
        } else {
            blocks[at] = Arc::default();
        }
    }

    pub(super) fn titles(&self, at: usize, tasks: &[Arc<Task>], title: &str) -> u128 {
        let titles = self.blocks[at].titles.get_or_init(|| {
            let mut titles = BTreeMap::new();
            let mut fold = Fold::default();
            for (i, task) in tasks.iter().enumerate() {
                *titles.entry(fold.title(&task.title)).or_default() |= 1u128 << i;
            }
            titles
        });
        titles.get(title).copied().unwrap_or_default()
    }

    pub(super) fn candidates(&self, at: usize, tasks: &[Arc<Task>], terms: &[Term], deep: bool) -> u128 {
        let block = self.blocks[at].fields.get_or_init(|| Block::of(tasks));
        let mut candidates = block.all;
        for term in terms {
            let mut matching = candidates;
            for &slot in &term.slots {
                matching &= block.row[slot] | if deep { block.text[slot] } else { 0 };
                if matching == 0 { break; }
            }
            for team in &term.teams {
                if let Some(mask) = block.teams.get(team) {
                    matching |= mask;
                }
            }
            candidates &= matching;
            if candidates == 0 { break; }
        }
        candidates
    }
}

#[derive(Debug)]
struct Block {
    all: u128,
    row: Box<[u128]>,
    text: Box<[u128]>,
    teams: BTreeMap<String, u128>,
}

impl Block {
    fn of(tasks: &[Arc<Task>]) -> Self {
        let mut block = Self {
            all: 0, row: vec![0; SLOTS].into_boxed_slice(), text: vec![0; SLOTS].into_boxed_slice(), teams: BTreeMap::new(),
        };
        let mut fold = Fold::default();
        for (i, task) in tasks.iter().enumerate() {
            let bit = 1u128 << i;
            block.all |= bit;
            if let Some(id) = &task.team_id {
                *block.teams.entry(id.clone()).or_default() |= bit;
            }
            let row = [&task.id, &task.title].into_iter().chain(task.labels.iter()).chain(task.assignee.iter()).chain(task.team_id.iter());
            for field in row {
                fold.grams(field, 3, |slot| block.row[slot] |= bit);
            }
            for field in std::iter::once(&task.body).chain(task.comments.iter().map(|comment| &comment.body)) {
                fold.grams(field, 3, |slot| block.text[slot] |= bit);
            }
        }
        block
    }
}

pub(super) struct Term {
    slots: Vec<usize>,
    teams: Vec<String>,
}

impl Term {
    pub(super) fn new(word: &str, pattern: &Regex, teams: &BTreeMap<String, String>) -> Self {
        let mut slots = Vec::new();
        Fold::default().grams(word, word.chars().take(3).count(), |slot| slots.push(slot));
        let teams = teams.iter().filter(|(_, name)| pattern.is_match(name)).map(|(id, _)| id.clone()).collect();
        Self { slots, teams }
    }
}

/// Use the regex engine's simple case classes, including e.g. ς/Σ and ſ/S.
/// The minimum member of an ASCII letter's class is its uppercase spelling.
#[derive(Default)]
struct Fold(BTreeMap<char, char>);

impl Fold {
    fn letter(&mut self, c: char) -> char {
        if c.is_ascii() { return c.to_ascii_uppercase(); }
        *self.0.entry(c).or_insert_with(|| {
            let mut class = ClassUnicode::new([ClassUnicodeRange::new(c, c)]);
            class.case_fold_simple();
            class.ranges()[0].start()
        })
    }

    fn title(&mut self, text: &str) -> String {
        text.chars().map(|c| self.letter(c)).collect()
    }

    fn grams(&mut self, field: &str, width: usize, mut visit: impl FnMut(usize)) {
        let mut window = 0u64;
        for (i, c) in field.chars().enumerate() {
            let c = self.letter(c);
            window = (window << 21) | u64::from(c);
            for size in 1..=width.min(i + 1) {
                let gram = window & ((1u64 << (21 * size)) - 1);
                visit((gram.wrapping_mul(0x9e3779b97f4a7c15) >> (64 - SLOTS.ilog2())) as usize);
            }
        }
    }
}

pub(super) fn title_key(query: &str) -> String {
    Fold::default().title(query.trim())
}
