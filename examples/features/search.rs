//! Search by lemma: documents and queries meet at the dictionary form, and
//! `Index` ranks the documents with BM25.
//!
//!     cargo run --example search

use morph_fst::Lexer;

const DOCS: [&str; 5] = [
    "The children were running home before the storm.",
    "She ran a marathon last spring.",
    "Mice eat the farmers' stored grain.",
    "Meeting notes: the runners discussed training plans.",
    "A mouse ran across the kitchen.",
];

fn main() -> morph_fst::Result<()> {
    let lx = Lexer::bundled("english")?;

    // The keys: run, runs, ran and running all become `run`.
    for doc in DOCS {
        println!("{:?}", lx.terms(doc));
    }

    let mut index = lx.index(DOCS);
    for query in ["run", "child runs", "mouse", "farmer stores"] {
        println!("\n{query:?} -> {:?}", lx.terms(query));
        for (id, score) in index.search(query) {
            println!("    {score:.2}  {}", DOCS[id]);
        }
    }

    // Documents can be added later; ids keep counting.
    let id = index.add("The runner rested after the run.");
    println!("\nadded doc {id}; \"run\" now scores {:.2} there", index.score("run", id));
    Ok(())
}
