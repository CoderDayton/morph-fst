//! Everything a `Word` tells you: its kind, its parts, other readings and the
//! full detail.
//!
//!     cargo run --example words

use morph_fst::{Kind, Lexer, WordOutput};

fn main() -> morph_fst::Result<()> {
    let lx = Lexer::bundled("english")?;

    let text = "Yesterday Kowalski's unhappiest dogs were blorfing at 4.50 on www.example.com!";
    println!("{text}\n");
    for word in lx.analyze_text(text) {
        let what = match word.kind() {
            Kind::Known => "in the grammar",
            Kind::Guessed => "known endings, guessed stem",
            Kind::Unsplit => "no reading, cut into pieces",
            Kind::Name => "a name, kept whole",
            Kind::Literal => "not a word, kept whole",
            _ => "other",
        };
        // `span` points into the original text.
        println!("{:<16} {:?} {what}", word.text(), word.span());
        for part in word.parts() {
            let guessed = if word.kind() == Kind::Guessed && !part.is_known() { "  (guessed)" } else { "" };
            println!("    {:<10} lemma={:<10} tag={}{guessed}", part.text(), part.lemma(), part.tag());
        }
    }

    // Derivation stays in the lemma; only inflection is removed.
    println!();
    for w in ["mice", "went", "runners", "happily", "better"] {
        println!("{w:<10} lemma={}", lx.analyze(w).lemma());
    }

    println!();
    let leaves = lx.analyze("leaves");
    println!("leaves     best: {}", leaves);
    for reading in leaves.alternatives() {
        let parts: Vec<String> = reading.iter().map(|p| format!("{}<{}>", p.lemma(), p.tag())).collect();
        println!("           also: {}", parts.join(" + "));
    }

    // `detail` is the precise layer: byte spans into the normalized word, and
    // every reading.
    println!("\ndetail of \"stopped\":");
    if let WordOutput::Analyzed { best, all } = lx.analyze("stopped").detail() {
        for m in best {
            println!("    {}..{}  {:<6} lemma={} tag={}", m.start, m.end, m.surface, m.lemma, m.tag);
        }
        println!("    {} reading(s) in all", all.len());
    }
    Ok(())
}
