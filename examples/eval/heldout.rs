//! How well a generated grammar reads lemmas it never saw.
//!
//! `cargo run --release --example heldout -- <unimorph.tsv>...` takes 4000
//! evenly spaced lemmas (`--lemmas N` to change), holds out every tenth,
//! generates a grammar from the rest and reads each held-out form in hybrid
//! mode. A reading is right when it has the form's lemma and exact features.
//!
//! One line per table: name, top-reading features, top-reading lemma and
//! features, and lemma and features in some reading. `--save FILE` writes
//! those lines; `--baseline FILE` prints each change against a saved run
//! and exits with an error when any score drops. The tables are CC BY-SA:
//! fetch them (`https://raw.githubusercontent.com/unimorph/<code>/master/<code>`),
//! never commit them. `examples/eval/heldout.baseline` holds the current scores.

use morph_fst::generate::from_unimorph;
use morph_fst::normalize::{compose_hangul, normalize};
use morph_fst::{Lexer, Mode, Segment, WordOutput};
use std::collections::{BTreeMap, BTreeSet};

type Feats = BTreeSet<String>;
type Reading = (String, Feats);

fn feats(s: &str) -> impl Iterator<Item = String> + '_ {
    s.split(';').filter(|f| !f.is_empty()).map(|f| f.trim_start_matches('?').to_string())
}

/// A whole form's features. A part of speech is dropped when a subtype of
/// it is there: UniMorph writes a converb both `V;V.CVB` and `V.CVB`.
fn canon(all: impl Iterator<Item = String>) -> Feats {
    let mut f: Feats = all.collect();
    let bases: Vec<String> = f.iter().filter_map(|t| t.split_once('.').map(|(b, _)| b.to_string())).collect();
    for b in bases {
        f.remove(&b);
    }
    f
}

fn key(lemma: &str) -> String {
    compose_hangul(lemma).to_lowercase()
}

fn reading(segs: &[Segment]) -> Reading {
    let lemma = match segs.first() {
        Some(Segment::Morph(m)) => m.lemma.clone(),
        Some(Segment::Unknown { lemma, .. }) => lemma.clone(),
        None => String::new(),
    };
    let tags = segs.iter().flat_map(|s| match s {
        Segment::Morph(m) => feats(&m.tag),
        Segment::Unknown { guess, .. } => feats(guess),
    });
    (lemma, canon(tags))
}

fn readings(out: &WordOutput) -> Vec<Reading> {
    match out {
        WordOutput::Analyzed { all, .. } => all
            .iter()
            .map(|a| (a.first().map(|m| m.lemma.clone()).unwrap_or_default(), canon(a.iter().flat_map(|m| feats(&m.tag)))))
            .collect(),
        WordOutput::Hybrid { all, .. } => all.iter().map(|r| reading(r)).collect(),
        WordOutput::Fallback(_) => Vec::new(),
    }
}

type Scores = [f64; 3];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let usage = "usage: heldout <unimorph.tsv>... [--lemmas N] [--save FILE] [--baseline FILE]";
    let (mut paths, mut want, mut save, mut baseline) = (Vec::new(), 4000, None, None);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--lemmas" => want = args.next().ok_or(usage)?.parse()?,
            "--save" => save = Some(args.next().ok_or(usage)?),
            "--baseline" => baseline = Some(args.next().ok_or(usage)?),
            _ => paths.push(a),
        }
    }
    if paths.is_empty() {
        return Err(usage.into());
    }
    let old: BTreeMap<String, Scores> = match &baseline {
        Some(b) => std::fs::read_to_string(b)?.lines().filter_map(parse_line).collect(),
        None => BTreeMap::new(),
    };
    let (mut lines, mut dropped) = (String::new(), Vec::new());
    for path in &paths {
        let name = std::path::Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or(path).to_string();
        let s = score(path, want)?.map(|v| (v * 10.0).round() / 10.0);
        let line = format!("{name}\t{:.1}\t{:.1}\t{:.1}", s[0], s[1], s[2]);
        let delta = old.get(&name).map(|o| {
            if s.iter().zip(o).any(|(n, o)| n < o) {
                dropped.push(name.clone());
            }
            format!("\t({:+.1} {:+.1} {:+.1})", s[0] - o[0], s[1] - o[1], s[2] - o[2])
        });
        println!("{line}{}", delta.unwrap_or_default());
        lines.push_str(&line);
        lines.push('\n');
    }
    if let Some(f) = save {
        std::fs::write(f, lines)?;
    }
    if !dropped.is_empty() {
        return Err(format!("scores dropped: {}", dropped.join(" ")).into());
    }
    Ok(())
}

fn parse_line(l: &str) -> Option<(String, Scores)> {
    let mut cols = l.split('\t');
    let name = cols.next()?.to_string();
    let mut s = [0.0; 3];
    for v in &mut s {
        *v = cols.next()?.parse().ok()?;
    }
    Some((name, s))
}

/// Top features, top lemma + features, lemma + features in some reading (%).
fn score(path: &str, want: usize) -> Result<Scores, Box<dyn std::error::Error>> {
    let mut by_lemma: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for line in std::fs::read_to_string(path)?.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if let [lemma, form, tags, ..] = cols[..] {
            if !lemma.contains(' ') && !form.contains(' ') {
                by_lemma.entry(lemma.to_string()).or_default().push((form.to_string(), tags.to_string()));
            }
        }
    }
    let (mut train, mut test) = (String::new(), Vec::new());
    for (i, (lemma, rows)) in by_lemma.iter().step_by((by_lemma.len() / want).max(1)).enumerate() {
        for (form, tags) in rows {
            if i % 10 == 9 {
                test.push((lemma, form, tags));
            } else {
                train.push_str(&format!("{lemma}\t{form}\t{tags}\n"));
            }
        }
    }
    let generated = from_unimorph(&train)?;
    let lx = Lexer::compile(&generated.spec)?;
    let mut gold: BTreeMap<&str, Vec<(String, Feats)>> = BTreeMap::new();
    for (lemma, form, tags) in &test {
        gold.entry(form).or_default().push((key(&normalize(lemma, &lx.mt.norm)), canon(feats(tags))));
    }
    let (mut top_feats, mut top_both, mut any_both) = (0, 0, 0);
    for (_, form, _) in &test {
        let found = readings(&lx.lex(&normalize(form, &lx.mt.norm), Mode::Hybrid));
        let right = |r: &Reading| gold.get(form.as_str()).is_some_and(|g| g.iter().any(|(l, f)| key(&r.0) == *l && r.1 == *f));
        let top = found.first();
        top_feats += top.is_some_and(|r| gold.get(form.as_str()).is_some_and(|g| g.iter().any(|(_, f)| r.1 == *f))) as usize;
        top_both += top.is_some_and(right) as usize;
        any_both += found.iter().any(right) as usize;
    }
    let pc = |n: usize| 100.0 * n as f64 / test.len().max(1) as f64;
    Ok([pc(top_feats), pc(top_both), pc(any_both)])
}
