//! Hybrid and strict mode: what happens to words the grammar does not know.
//!
//! Hybrid, the default, guesses an unknown stem from known stems that end the
//! same way and keeps the known endings. Strict accepts only what the grammar
//! spells and cuts the rest into subword pieces.
//!
//!     cargo run --example modes

use morph_fst::{Kind, Lexer, Mode, Word};

fn parts(word: &Word) -> String {
    if word.kind() == Kind::Unsplit {
        return format!("Unsplit: {}", word.tokens().join(" "));
    }
    let parts: Vec<String> = word.parts().iter().map(|p| format!("{}<{}>", p.lemma(), p.tag())).collect();
    format!("{:?}: {}", word.kind(), parts.join(" + "))
}

fn main() -> morph_fst::Result<()> {
    let hybrid = Lexer::bundled("english")?;
    let strict = Lexer::bundled("english")?.mode(Mode::Strict);

    for w in ["unhappiness", "blorfing", "blorfed", "blorties", "reblorfs"] {
        println!("{w}");
        println!("    hybrid  {}", parts(&hybrid.analyze(w)));
        println!("    strict  {}", parts(&strict.analyze(w)));
    }

    // Hybrid must equal strict on every word strict accepts.
    for w in ["unhappiness", "stopped", "children"] {
        assert_eq!(hybrid.analyze(w).tokens(), strict.analyze(w).tokens());
    }

    // The spelling rules run backwards on a guess: "blorties" is read like
    // "cities", so its lemma is "blorty".
    println!("\nblorties -> lemma {}", hybrid.analyze("blorties").lemma());
    Ok(())
}
