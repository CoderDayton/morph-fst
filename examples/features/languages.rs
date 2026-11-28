//! A tour of the bundled languages: one sentence each, read word by word.
//!
//!     cargo run --example languages

use morph_fst::Lexer;

const SAMPLES: [(&str, &str); 6] = [
    ("english", "The unhappiest children stopped running"),
    ("turkish", "Kitaplarımızdan geliyorum saatler"),
    ("spanish", "Empiece las canciones imposibles"),
    ("french", "Nous mangeons chez l'homme heureusement"),
    ("korean", "학생이 서울로 갔어요"),
    ("igbo", "ịga eri hụrụ"),
];

fn main() -> morph_fst::Result<()> {
    for (name, text) in SAMPLES {
        let lx = Lexer::bundled(name)?;
        println!("{name}: {text}");
        for word in lx.analyze_text(text) {
            println!("    {:<18} {:<8} {}", word.text(), format!("{:?}", word.kind()), word.tokens().join(" "));
        }
    }
    Ok(())
}
