//! The experimental factored encoder: one token per word, carrying its lemma,
//! inflection, spelling variant, case and leading space as separate fields.
//! Design: docs/factored-encoding.md.
//!
//!     cargo run --release --example encoder [corpus.txt]
//!
//! With a corpus file, the table and pieces are built from its first quarter
//! and measured on the other three.

use morph_fst::encoder::{Encoder, Unit};
use morph_fst::Lexer;
use std::time::Instant;

const CORPUS: &str = "\
The dog walked home. Dogs walk every day, and the dog walks fast.
She was walking her dogs when it started raining. It rains a lot here.
We don't know why the children ran, but they run home at 5 o'clock.
fn main() { let walked_dogs = count(\"dogs\"); println!(\"{walked_dogs}\"); }
";

fn measure(enc: &Encoder, held: &str, trained: usize, built: f64) {
    let start = Instant::now();
    let tokens = enc.encode(held);
    let secs = start.elapsed().as_secs_f64();
    let mb = held.len() as f64 / 1e6;
    let share = |f: fn(&Unit) -> bool| 100.0 * tokens.iter().filter(|t| f(&t.unit)).count() as f64 / tokens.len().max(1) as f64;
    println!("built from {:.1} MB in {built:.1} s; measured on {mb:.1} MB held out", trained as f64 / 1e6);
    println!("    {:.3} tokens per byte, encode {:.1} MB/s", tokens.len() as f64 / held.len().max(1) as f64, mb / secs);
    println!(
        "    tokens: {:.1}% words, {:.1}% punctuation, {:.1}% clitics, {:.1}% digit groups, {:.1}% fallback pieces",
        share(|u| matches!(u, Unit::Word { .. })),
        share(|u| matches!(u, Unit::Punct(_))),
        share(|u| matches!(u, Unit::Clitic(_))),
        share(|u| matches!(u, Unit::Digits { .. })),
        share(|u| matches!(u, Unit::Piece(_))),
    );
    let exact = enc.decode(&tokens).as_deref() == Some(held);
    println!("    round trip exact: {exact}");
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lx = Lexer::bundled("english")?;
    let file = std::env::args().nth(1).map(std::fs::read_to_string).transpose()?;

    // The table comes from the corpus: every word the grammar knows, ranked
    // by lemma frequency.
    let (train, merges) = match &file {
        Some(text) => (&text[..text[text.len() / 4..].find('\n').map_or(text.len(), |i| text.len() / 4 + i)], 8_000),
        None => (CORPUS, 500),
    };
    let start = Instant::now();
    let enc = Encoder::from_text(&lx, train, 50_000, merges);
    let built = start.elapsed();
    println!("{} lemmas, {} surface forms, {} pieces", enc.lemmas().len(), enc.forms(), enc.pieces().len());
    if let Some(text) = &file {
        measure(&enc, &text[train.len()..], train.len(), built.as_secs_f64());
    }
    println!();

    let text = "The Dogs WALKED home; they don't walk_dogs at 12345.";
    let tokens = enc.encode(text);
    println!("{text}");
    for t in &tokens {
        let what = match t.unit {
            Unit::Word { lemma, inflection, variant } => {
                let infl = &enc.inflections()[usize::from(inflection)];
                let infl = if infl.is_empty() { String::new() } else { format!(" + {infl}") };
                format!("word   {}{infl} (variant {variant})", enc.lemmas()[lemma as usize])
            }
            Unit::Clitic(k) => format!("clitic {}", morph_fst::encoder::CLITICS[usize::from(k)]),
            Unit::Digits { value, len } => format!("digits {value:0w$}", w = usize::from(len)),
            Unit::Spaces(n) => format!("{n} spaces"),
            Unit::Punct(k) => format!("punct  {:?}", enc.punctuation()[usize::from(k)]),
            Unit::Piece(id) => format!("piece {:?}", String::from_utf8_lossy(enc.pieces().piece(id).unwrap_or_default())),
        };
        println!("    {:<9} {:<6} {what}", format!("{:?}", t.space), format!("{:?}", t.case));
    }

    // "Dogs", "WALKED" and "walk" share lemma ids with their other forms,
    // and decoding gives back the exact text.
    assert_eq!(enc.decode(&tokens).as_deref(), Some(text));
    println!("\n{} tokens for {} bytes; decodes exactly", tokens.len(), text.len());
    Ok(())
}
