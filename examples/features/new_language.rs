//! Build a lexer for a language that is not bundled, from whatever data
//! exists: inflection tables, a plain word list, or a grammar written by hand.
//!
//!     cargo run --example new_language

use morph_fst::{Kind, Lexer};

// UniMorph rows: lemma<TAB>form<TAB>features. Real tables come from
// https://unimorph.github.io, or `morph-fst new <code>` downloads one.
const TABLES: &str = "\
hablar\thablar\tV;NFIN
hablar\thablo\tV;IND;PRS;1;SG
hablar\thablas\tV;IND;PRS;2;SG
hablar\thabla\tV;IND;PRS;3;SG
cantar\tcantar\tV;NFIN
cantar\tcanto\tV;IND;PRS;1;SG
cantar\tcantas\tV;IND;PRS;2;SG
cantar\tcanta\tV;IND;PRS;3;SG
";

const SPEC: &str = "\
LEXICON Root
  0 Nouns ;
LEXICON Nouns @open=N
  cat  N Plural ;
  dog  N Plural ;
  fox  N Plural ;
LEXICON Plural
  0 SG # ;
  s PL # ;
RULES
  x_es: x -> xe / _ +{s} ;
";

fn show(lx: &Lexer, words: &[&str]) {
    for w in words {
        let word = lx.analyze(w);
        println!("    {w:<10} {:<8} lemma={:<8} {:?}", format!("{:?}", word.kind()), word.lemma(), word.tokens());
    }
}

fn main() -> morph_fst::Result<()> {
    println!("from tables (features and lemmas):");
    let lx = Lexer::builder().unimorph(TABLES).build()?;
    show(&lx, &["hablas", "canto"]);

    // Verbs found only in the list get discovered endings, without features.
    println!("tables + a word list (the list covers verbs the tables miss):");
    let words = "tomar tomo tomas toma bailar bailo bailas baila nadar nado nadas nada";
    let lx = Lexer::builder().unimorph(TABLES).words(words).build()?;
    show(&lx, &["hablas", "bailas"]);

    println!("a word list alone (paradigms discovered, no features):");
    let words = "walk walks walked walking talk talks talked talking jump jumps jumped jumping \
                 kick kicks kicked kicking play plays played playing";
    let lx = Lexer::builder().words(words).build()?;
    show(&lx, &["talked", "kicking"]);

    // "foxs" breaks the x_es rule, so the grammar rejects it and hybrid
    // mode can only guess.
    println!("a hand-written spec (exactly your grammar):");
    let lx = Lexer::builder().spec(SPEC).build()?;
    show(&lx, &["cats", "foxes", "foxs"]);
    assert_eq!(lx.analyze("foxes").kind(), Kind::Known);

    let path = std::env::temp_dir().join("nouns.mcfu");
    lx.save(&path)?;
    assert_eq!(Lexer::load(&path)?, lx);
    println!("saved to {}", path.display());
    Ok(())
}
