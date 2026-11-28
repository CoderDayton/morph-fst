//! One sentence, four ways to split it: words, morphemes, lemmas and model
//! pieces.
//!
//!     cargo run --example split

use morph_fst::{Lexer, Split};

fn main() -> morph_fst::Result<()> {
    let lx = Lexer::bundled("english")?;
    let text = "The unhappiest children weren't blorfing in 2024.";
    println!("{text}\n");

    for (how, note) in [
        (Split::Words, "as written"),
        (Split::Morphemes, "morphemes, normalized; literals stay whole"),
        (Split::Lemmas, "one search key per word; punctuation dropped"),
        (Split::Pieces, "WordPiece-style pieces for a model"),
    ] {
        println!("{how:?}: {note}");
        println!("    {}", lx.split(text, how).join(" | "));
    }

    // `terms` is the same as `Split::Lemmas`, for search.
    assert_eq!(lx.terms(text), lx.split(text, Split::Lemmas));
    Ok(())
}
