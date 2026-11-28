//! The experimental factored encoder: one token per word, carrying its lemma,
//! inflection, spelling variant, case and leading space as separate fields.
//! Design: docs/factored-encoding.md.
//!
//!     cargo run --release --example encoder

use morph_fst::encoder::{Encoder, Unit};
use morph_fst::Lexer;

const CORPUS: &str = "\
The dog walked home. Dogs walk every day, and the dog walks fast.
She was walking her dogs when it started raining. It rains a lot here.
We don't know why the children ran, but they run home at 5 o'clock.
fn main() { let walked_dogs = count(\"dogs\"); println!(\"{walked_dogs}\"); }
";

fn main() -> morph_fst::Result<()> {
    let lx = Lexer::bundled("english")?;

    // The table comes from the corpus: every word the grammar knows, ranked
    // by lemma frequency. 500 merges train the fallback pieces.
    let enc = Encoder::from_text(&lx, CORPUS, 50_000, 500);
    println!("{} lemmas, {} surface forms, {} pieces\n", enc.lemmas().len(), enc.forms(), enc.pieces().len());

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
