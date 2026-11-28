//! Quickstart: get a lexer, analyze a word and a sentence, save the lexer.
//!
//!     cargo run --example quickstart

use morph_fst::Lexer;

fn main() -> morph_fst::Result<()> {
    // 1. A bundled language: compiled into the library, no download.
    let lx = Lexer::bundled("english")?;

    // 2. One word: its kind, its dictionary form and its morphemes.
    let word = lx.analyze("unhappiest");
    println!("{}: {:?}, lemma {}", word.text(), word.kind(), word.lemma());
    println!("    tokens {:?}", word.tokens());

    // 3. Running text: tokenized, normalized, one `Word` per token.
    //    "blorfing" is not in the grammar; its stem is guessed.
    for word in lx.analyze_text("The children were blorfing happily.") {
        println!("{:<10} {:<8} lemma={}", word.text(), format!("{:?}", word.kind()), word.lemma());
    }

    // 4. Save the compiled lexer as one file; loading skips compilation.
    let path = std::env::temp_dir().join("english.mcfu");
    lx.save(&path)?;
    let back = Lexer::load(&path)?;
    assert_eq!(back.analyze("unhappiest").tokens(), word.tokens());
    println!("saved and reloaded {}", path.display());
    Ok(())
}
