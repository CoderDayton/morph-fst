mod pieces;
mod slots;

use std::collections::HashMap;
use std::ops::Range;

use pieces::Map;
pub use pieces::{Pieces, CHUNK, MAX_PIECE};
pub use slots::{case_of, slots, surface, Case, Kind, Slot, Space, MAX_RUN};

use crate::{Kind as WordKind, Lexer, Part};

pub const INFLECTIONS: [&str; 8] = ["PL", "3SG", "PAST", "PTCP", "PROG", "CMP", "SUP", "POSS"];

pub const CLITICS: [&str; 14] = [
    "n't", "'s", "'re", "'ll", "'ve", "'d", "'m", "n\u{2019}t", "\u{2019}s", "\u{2019}re", "\u{2019}ll", "\u{2019}ve",
    "\u{2019}d", "\u{2019}m",
];

pub const MAX_VARIANTS: usize = 8;

/// Sightings in training before a punctuation run becomes a unit: one
/// sighting is no evidence.
pub const MIN_COUNT: u64 = 2;

/// Punctuation runs kept as units; `Unit::Punct` indexes them with a `u8`.
pub const MAX_PUNCT: usize = 255;

pub const MAX_UNITS: usize = 200_000;

pub const MEMO: usize = 1 << 16;

pub const JOINERS: &str = "/\\._:@#$%=~";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unit {
    Word { lemma: u32, inflection: u16, variant: u8 },
    Clitic(u8),
    Digits { value: u16, len: u8 },
    Spaces(u8),
    Punct(u8),
    Piece(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    pub space: Space,
    pub case: Case,
    pub unit: Unit,
}

type Form = (u32, u16, u8);

#[derive(Clone, Debug, Default)]
pub struct Encoder {
    lemmas: Vec<String>,
    inflections: Vec<String>,
    forms: HashMap<String, Form>,
    spell: HashMap<Form, String>,
    punct: Vec<String>,
    punct_id: HashMap<String, u8>,
    pieces: Pieces,
}

enum Step {
    Done(Token),
    Raw(Space, Range<usize>),
}

impl Encoder {
    pub fn build<I, S>(lx: &Lexer, words: I, max_lemmas: usize) -> Encoder
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut counts: HashMap<String, u64> = HashMap::new();
        for w in words {
            let w = w.as_ref();
            if !w.is_empty() && w.chars().all(char::is_alphabetic) && case_of(w) != Case::Mixed {
                *counts.entry(w.to_lowercase()).or_default() += 1;
            }
        }
        let mut readings: Vec<(String, String, String, u64)> = counts
            .into_iter()
            .filter_map(|(w, n)| reading(lx, &w).map(|(l, i)| (l, i, w, n)))
            .collect();
        readings.sort_unstable();

        let mut mass: HashMap<&str, u64> = HashMap::new();
        for (lemma, _, _, n) in &readings {
            *mass.entry(lemma.as_str()).or_default() += n;
        }
        let mut ranked: Vec<(&str, u64)> = mass.into_iter().collect();
        ranked.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        ranked.truncate(max_lemmas);
        let lemma_id: HashMap<&str, u32> = ranked.iter().enumerate().map(|(k, l)| (l.0, k as u32)).collect();

        let mut infl: Vec<&str> = readings.iter().map(|r| r.1.as_str()).collect();
        infl.push("");
        infl.sort_unstable();
        infl.dedup();
        let infl_id: HashMap<&str, u16> = infl.iter().enumerate().map(|(k, i)| (*i, k as u16)).collect();

        let mut groups: HashMap<(u32, u16), Vec<(&str, u64)>> = HashMap::new();
        for (lemma, i, w, n) in &readings {
            let (Some(&l), Some(&i)) = (lemma_id.get(lemma.as_str()), infl_id.get(i.as_str())) else {
                continue;
            };
            groups.entry((l, i)).or_default().push((w.as_str(), *n));
        }

        let mut enc = Encoder {
            lemmas: ranked.iter().map(|l| l.0.to_string()).collect(),
            inflections: infl.iter().map(|i| i.to_string()).collect(),
            ..Encoder::default()
        };
        for ((l, i), mut ws) in groups {
            ws.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            for (v, (w, _)) in ws.into_iter().take(MAX_VARIANTS).enumerate() {
                let form = (l, i, v as u8);
                enc.forms.insert(w.to_string(), form);
                enc.spell.insert(form, w.to_string());
            }
        }
        enc
    }

    pub fn from_text(lx: &Lexer, text: &str, max_lemmas: usize, merges: usize) -> Encoder {
        let words = slots(text).into_iter().filter(|s| s.kind == Kind::Word).map(|s| &text[s.span]);
        let mut enc = Encoder::build(lx, words, max_lemmas);
        enc.learn_punct(text);
        enc.train_pieces(text, merges);
        enc
    }

    /// Keep the most frequent punctuation runs of `text` as units.
    pub fn learn_punct(&mut self, text: &str) {
        let slots = slots(text);
        let mut counts: HashMap<&str, u64> = HashMap::new();
        let mut i = 0;
        while i < slots.len() {
            if slots[i].kind != Kind::Punct {
                i += 1;
                continue;
            }
            let m = punct_end(&slots, i);
            let run = &text[slots[i].span.start..slots[m - 1].span.end];
            if run.len() <= MAX_PIECE {
                *counts.entry(run).or_default() += 1;
            }
            i = m;
        }
        let mut ranked: Vec<(&str, u64)> = counts.into_iter().filter(|c| c.1 >= MIN_COUNT).collect();
        ranked.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        ranked.truncate(MAX_PUNCT);
        self.punct = ranked.into_iter().map(|r| r.0.to_string()).collect();
        self.punct_id = self.punct.iter().enumerate().map(|(k, p)| (p.clone(), k as u8)).collect();
    }

    pub fn punctuation(&self) -> &[String] {
        &self.punct
    }

    pub fn train_pieces(&mut self, text: &str, merges: usize) {
        let raw = self.plan(text).into_iter().filter_map(|s| match s {
            Step::Raw(_, span) => Some(&text.as_bytes()[span]),
            Step::Done(_) => None,
        });
        self.pieces = Pieces::train(raw, merges, MAX_UNITS);
    }

    pub fn pieces(&self) -> &Pieces {
        &self.pieces
    }

    pub fn lemmas(&self) -> &[String] {
        &self.lemmas
    }

    pub fn inflections(&self) -> &[String] {
        &self.inflections
    }

    pub fn forms(&self) -> usize {
        self.forms.len()
    }

    pub fn encode(&self, text: &str) -> Vec<Token> {
        let mut out = Vec::with_capacity(text.len() / 4);
        let mut ids = Vec::new();
        let mut memo: Map<&[u8], Range<usize>> = Map::default();
        for step in self.plan(text) {
            match step {
                Step::Done(t) => out.push(t),
                Step::Raw(space, span) => {
                    let at = self.memo_pieces(&text.as_bytes()[span], &mut memo, &mut ids);
                    push_pieces(&ids[at], space, &mut out);
                }
            }
        }
        out
    }
    fn memo_pieces<'t>(&self, raw: &'t [u8], memo: &mut Map<&'t [u8], Range<usize>>, ids: &mut Vec<u32>) -> Range<usize> {
        if let Some(r) = memo.get(raw) {
            return r.clone();
        }
        if memo.len() >= MEMO {
            memo.clear();
            ids.clear();
        }
        let start = ids.len();
        self.pieces.encode(raw, ids);
        memo.insert(raw, start..ids.len());
        start..ids.len()
    }

    pub fn decode(&self, tokens: &[Token]) -> Option<String> {
        let mut out: Vec<u8> = Vec::new();
        for t in tokens {
            out.extend_from_slice(t.space.text().as_bytes());
            match t.unit {
                Unit::Word { lemma, inflection, variant } => {
                    out.extend_from_slice(t.case.apply(self.spell.get(&(lemma, inflection, variant))?).as_bytes());
                }
                Unit::Clitic(k) => out.extend_from_slice(t.case.apply(CLITICS.get(usize::from(k))?).as_bytes()),
                Unit::Digits { value, len } if (1..=3).contains(&len) && u32::from(value) < 10u32.pow(u32::from(len)) => {
                    out.extend_from_slice(format!("{value:0w$}", w = usize::from(len)).as_bytes());
                }
                Unit::Digits { .. } => return None,
                Unit::Spaces(n) => out.extend(std::iter::repeat_n(b' ', usize::from(n))),
                Unit::Punct(k) => out.extend_from_slice(self.punct.get(usize::from(k))?.as_bytes()),
                Unit::Piece(id) => out.extend_from_slice(self.pieces.piece(id)?),
            }
        }
        String::from_utf8(out).ok()
    }

    fn plan(&self, text: &str) -> Vec<Step> {
        let slots = slots(text);
        let mut out = Vec::with_capacity(slots.len());
        let mut i = 0;
        while i < slots.len() {
            let s = &slots[i];
            let raw = &text[s.span.clone()];
            if s.kind == Kind::Digit {
                let r = digit_end(&slots, i);
                let glued = slots.get(r).is_some_and(|n| n.space == Space::None && n.kind == Kind::Word);
                if !glued {
                    digits(text, &slots[i..r], &mut out);
                    i = r;
                    continue;
                }
            }
            if s.kind == Kind::Punct {
                let m = punct_end(&slots, i);
                let free = !slots.get(m).is_some_and(|n| self.joins(text, &slots[m - 1], n));
                let run = &text[s.span.start..slots[m - 1].span.end];
                if let Some(&k) = self.punct_id.get(run).filter(|_| free) {
                    out.push(Step::Done(Token { space: s.space, case: Case::Lower, unit: Unit::Punct(k) }));
                    i = m;
                    continue;
                }
            }
            let unit = match s.kind {
                Kind::Word => {
                    let glued = slots.get(i + 1).is_some_and(|n| n.space == Space::None && n.kind == Kind::Digit);
                    self.word(raw, s.case).filter(|_| !glued)
                }
                Kind::Clitic => clitic(raw, s.case).map(Unit::Clitic),
                Kind::Digit => None,
                Kind::Whitespace if raw.bytes().all(|b| b == b' ') => Some(Unit::Spaces(raw.len() as u8)),
                Kind::Punct | Kind::Whitespace => None,
            };
            if let Some(unit) = unit {
                let case = if matches!(unit, Unit::Word { .. } | Unit::Clitic(_)) { s.case } else { Case::Lower };
                out.push(Step::Done(Token { space: s.space, case, unit }));
                i += 1;
                continue;
            }
            let mut j = i + 1;
            if matches!(s.kind, Kind::Punct | Kind::Word | Kind::Digit) {
                while j < slots.len() && self.joins(text, &slots[j - 1], &slots[j]) {
                    j += 1;
                }
            }
            out.push(Step::Raw(s.space, s.span.start..slots[j - 1].span.end));
            i = j;
        }
        out
    }

    fn joins(&self, text: &str, prev: &Slot, next: &Slot) -> bool {
        if next.space != Space::None {
            return false;
        }
        match next.kind {
            Kind::Punct => true,
            Kind::Word => {
                let joiner = prev.kind == Kind::Punct && text[prev.span.clone()].chars().all(|c| JOINERS.contains(c));
                joiner || prev.kind == Kind::Digit || self.word(&text[next.span.clone()], next.case).is_none()
            }
            Kind::Digit => matches!(prev.kind, Kind::Word | Kind::Digit),
            Kind::Clitic | Kind::Whitespace => false,
        }
    }

    fn word(&self, raw: &str, case: Case) -> Option<Unit> {
        if case == Case::Mixed {
            return None;
        }
        let lower = raw.to_lowercase();
        let &(lemma, inflection, variant) = self.forms.get(&lower)?;
        (case.apply(&lower) == raw).then_some(Unit::Word { lemma, inflection, variant })
    }
}

fn push_pieces(ids: &[u32], space: Space, out: &mut Vec<Token>) {
    for (k, &id) in ids.iter().enumerate() {
        let space = if k == 0 { space } else { Space::None };
        out.push(Token { space, case: Case::Lower, unit: Unit::Piece(id) });
    }
}

fn punct_end(slots: &[Slot], i: usize) -> usize {
    let mut j = i + 1;
    while j < slots.len() && slots[j].kind == Kind::Punct && slots[j].space == Space::None {
        j += 1;
    }
    j
}

fn digit_end(slots: &[Slot], i: usize) -> usize {
    let mut j = i + 1;
    while j < slots.len() && slots[j].kind == Kind::Digit && slots[j].space == Space::None {
        j += 1;
    }
    j
}

fn digits(text: &str, run: &[Slot], out: &mut Vec<Step>) {
    let (Some(first), Some(last)) = (run.first(), run.last()) else { return };
    let all = &text[first.span.start..last.span.end];
    let mut at = 0;
    let mut take = match all.len() % 3 {
        0 => 3,
        n => n,
    };
    while at < all.len() {
        let group = &all[at..at + take];
        let value = group.bytes().fold(0u16, |v, b| v * 10 + u16::from(b - b'0'));
        let space = if at == 0 { first.space } else { Space::None };
        let unit = Unit::Digits { value, len: take as u8 };
        out.push(Step::Done(Token { space, case: Case::Lower, unit }));
        at += take;
        take = 3;
    }
}

fn clitic(raw: &str, case: Case) -> Option<u8> {
    if case == Case::Mixed {
        return None;
    }
    let lower = raw.to_lowercase();
    let k = CLITICS.iter().position(|c| *c == lower)?;
    (case.apply(&lower) == raw).then_some(k as u8)
}

fn reading(lx: &Lexer, lower: &str) -> Option<(String, String)> {
    let word = lx.analyze(lower);
    (word.kind() == WordKind::Known).then(|| split(word.parts()))
}

fn split(parts: &[Part]) -> (String, String) {
    let mut stem: Vec<&str> = Vec::new();
    let mut infl: Vec<&str> = Vec::new();
    for p in parts {
        let mut tags = p.tag().split('+');
        let head = tags.next().unwrap_or("");
        if INFLECTIONS.contains(&head) {
            infl.push(head);
            continue;
        }
        stem.push(p.lemma());
        infl.extend(tags.filter(|t| INFLECTIONS.contains(t)));
    }
    (stem.join("+"), infl.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mode;

    const TEXT: &str = "The dogs walked home. A dog walks; we were walking and he WALKED. \
        Leaves fell, the leaf fell, she leaves. Don't the children's geese go? They went. \
        blorfing blorfed fn main() -> Result<(), Error> { serde_json::to_string(&x)?; } \
        blorfing iPhone serde_json::from_str(&s)?; -> Result<(), Error>";

    fn encoder() -> Option<Encoder> {
        let lx = Lexer::bundled("english").ok()?.mode(Mode::Strict);
        Some(Encoder::from_text(&lx, TEXT, 50_000, 500))
    }

    fn word(e: &Encoder, w: &str) -> Option<(u32, u16)> {
        match e.encode(w).first()?.unit {
            Unit::Word { lemma, inflection, .. } => Some((lemma, inflection)),
            _ => None,
        }
    }

    #[test]
    fn the_table_builds_from_text() {
        let e = encoder();
        assert!(e.as_ref().is_some_and(|e| e.forms() > 20 && e.lemmas().len() > 15));
    }

    #[test]
    fn every_text_round_trips() {
        let Some(e) = encoder() else { return };
        let cases = [
            TEXT,
            "",
            "  indented\n    code_here(fooBar, HTTPServer);\t\r\n",
            "naïve café — 東京 iPhone blorfing 12,345.67 it\u{2019}s CAN'T",
            "walked\n\n\nWalked WALKED wAlked",
        ];
        for text in cases {
            assert_eq!(e.decode(&e.encode(text)).as_deref(), Some(text), "{text:?}");
        }
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let alphabet: Vec<char> = "aZé 東\n\t'’-_0x.Walked".chars().collect();
        for _ in 0..500 {
            let mut s = String::new();
            for _ in 0..24 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                s.push(alphabet[(seed % alphabet.len() as u64) as usize]);
            }
            assert_eq!(e.decode(&e.encode(&s)).as_deref(), Some(s.as_str()), "{s:?}");
        }
    }

    #[test]
    fn forms_of_one_word_share_a_lemma() {
        let Some(e) = encoder() else { return };
        let (walk, past) = word(&e, "walked").unwrap_or_default();
        assert_eq!(word(&e, "walks").map(|w| w.0), Some(walk));
        assert_eq!(word(&e, "Walked"), Some((walk, past)));
        assert_eq!(word(&e, "WALKED"), Some((walk, past)));
        assert_eq!(e.lemmas()[walk as usize], "walk");
        assert_eq!(e.inflections()[past as usize], "PAST");
        let went = word(&e, "went").unwrap_or_default();
        assert_eq!(e.inflections()[went.1 as usize], "PAST");
    }

    #[test]
    fn unknown_words_fall_back_to_learned_pieces() {
        let Some(e) = encoder() else { return };
        let units: Vec<Unit> = e.encode("blorfing").iter().map(|t| t.unit).collect();
        assert!(units.iter().all(|u| matches!(u, Unit::Piece(_))));
        assert!(units.len() <= 2, "{units:?}");
        assert_eq!(e.encode("iPhone").len(), 2);
        assert_eq!(e.encode("::").len(), 1);
        assert_eq!(e.encode("->").len(), 1);
        assert_eq!(e.encode("zqxv").len(), 4);
    }

    #[test]
    fn pieces_span_code_joiners_but_not_prose() {
        let Some(e) = encoder() else { return };
        let kinds = |s: &str| -> Vec<bool> { e.encode(s).iter().map(|t| matches!(t.unit, Unit::Word { .. })).collect() };
        assert!(kinds("/home/dogs").iter().all(|w| !w));
        assert!(kinds("serde_json::to_string").iter().all(|w| !w));
        assert_eq!(kinds("(the dogs)"), [false, true, true, false]);
        assert!(kinds("well-walked").contains(&true));
        for s in ["/home/dogs", "x.walked", "(the dogs)", "a/b/c.rs:12"] {
            assert_eq!(e.decode(&e.encode(s)).as_deref(), Some(s));
        }
    }

    #[test]
    fn punctuation_runs_are_units() {
        let Some(e) = encoder() else { return };
        let units = |s: &str| -> Vec<Unit> { e.encode(s).iter().map(|t| t.unit).collect() };
        assert!(matches!(units("dogs.")[..], [Unit::Word { .. }, Unit::Punct(_)]), "{:?}", units("dogs."));
        assert!(matches!(units("::")[..], [Unit::Punct(_)]));
        assert!(units("dogs, home").iter().any(|u| matches!(u, Unit::Punct(_))));
        assert!(units("^~^").iter().all(|u| matches!(u, Unit::Piece(_))), "unseen run");
        assert!(units("/home/dogs").iter().all(|u| matches!(u, Unit::Piece(_))), "code stays a piece run");
        for s in ["dogs.", "(the dogs)", "a -> b", "^~^", "x::y", "dogs.\n\n", ".."] {
            assert_eq!(e.decode(&e.encode(s)).as_deref(), Some(s));
        }
    }

    #[test]
    fn pieces_never_cross_a_space() {
        let Some(e) = encoder() else { return };
        let t = e.encode("blorfing blorfing");
        assert_eq!(t.iter().filter(|t| t.space == Space::Space).count(), 1);
        assert_eq!(e.decode(&t).as_deref(), Some("blorfing blorfing"));
    }

    #[test]
    fn one_slot_per_known_word() {
        let Some(e) = encoder() else { return };
        let tokens = e.encode("The dogs walked home.");
        assert_eq!(tokens.len(), 5);
        assert_eq!(tokens[1].space, Space::Space);
        assert_eq!(tokens[0].case, Case::Title);
    }

    #[test]
    fn clitics_and_digits_are_units() {
        let Some(e) = encoder() else { return };
        let units: Vec<Unit> = e.encode("don't 42").iter().map(|t| t.unit).collect();
        assert_eq!(units[1], Unit::Clitic(0));
        assert_eq!(&units[2..], [Unit::Digits { value: 42, len: 2 }]);
    }

    #[test]
    fn numbers_group_by_three_from_the_right() {
        let Some(e) = encoder() else { return };
        let units = |s: &str| -> Vec<Unit> { e.encode(s).iter().map(|t| t.unit).collect() };
        assert_eq!(units("12345"), [Unit::Digits { value: 12, len: 2 }, Unit::Digits { value: 345, len: 3 }]);
        assert_eq!(units("007"), [Unit::Digits { value: 7, len: 3 }]);
        assert_eq!(units("1000000").len(), 3);
        for s in ["12345", "007", "0", "1,000,000.50", "3.14 and 2026-11-13", "9999999999999999999999"] {
            assert_eq!(e.decode(&e.encode(s)).as_deref(), Some(s));
        }
    }

    #[test]
    fn digits_glued_to_letters_become_pieces() {
        let Some(e) = encoder() else { return };
        for s in ["3fa9c1", "0x1F", "v2", "sha256sum", "a1b2c3"] {
            let t = e.encode(s);
            assert!(t.iter().all(|t| matches!(t.unit, Unit::Piece(_))), "{s}: {t:?}");
            assert_eq!(e.decode(&t).as_deref(), Some(s));
        }
        let t = e.encode("page 12");
        assert!(matches!(t.last().map(|t| t.unit), Some(Unit::Digits { value: 12, len: 2 })));
    }

    #[test]
    fn a_token_outside_the_table_does_not_decode() {
        let Some(e) = encoder() else { return };
        let bad = Token { space: Space::None, case: Case::Lower, unit: Unit::Word { lemma: u32::MAX, inflection: 0, variant: 0 } };
        assert_eq!(e.decode(&[bad]), None);
        for unit in [Unit::Digits { value: 100, len: 2 }, Unit::Digits { value: 1, len: 0 }, Unit::Digits { value: 1, len: 4 }] {
            assert_eq!(e.decode(&[Token { space: Space::None, case: Case::Lower, unit }]), None);
        }
        let half = Token { space: Space::None, case: Case::Lower, unit: Unit::Piece(0xC3) };
        assert_eq!(e.decode(&[half]), None);
        let none = Token { space: Space::None, case: Case::Lower, unit: Unit::Piece(u32::MAX) };
        assert_eq!(e.decode(&[none]), None);
        let punct = Token { space: Space::None, case: Case::Lower, unit: Unit::Punct(u8::MAX) };
        assert_eq!(e.decode(&[punct]), None);
    }
}
