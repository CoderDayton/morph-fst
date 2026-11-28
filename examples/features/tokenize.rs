//! The tokenizer on its own: no lexicon, lossless spans, one class per token.
//!
//!     cargo run --example tokenize

use morph_fst::{tokenize, Class};

fn main() {
    let text = "Dr. Smith's e-mail: x@y.com costs $4.50! Don't visit https://a.b/c?d=1, e.g. the U.S. ... (3rd)";
    println!("{text}\n");

    for token in tokenize(text) {
        let piece = &text[token.span()];
        println!("{piece:<20} {:?}", token.class());
    }

    // Only whitespace lies between tokens, so the spans rebuild the text.
    let tokens = tokenize(text);
    let mut rebuilt = String::new();
    let mut at = 0;
    for t in &tokens {
        rebuilt.push_str(&text[at..t.span().start]);
        rebuilt.push_str(&text[t.span()]);
        at = t.span().end;
    }
    rebuilt.push_str(&text[at..]);
    assert_eq!(rebuilt, text);

    let words = tokens.iter().filter(|t| t.class() == Class::Word).count();
    println!("\n{} tokens, {words} of them words", tokens.len());
}
