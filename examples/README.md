# Examples

Each example runs with `cargo run --release --example <name>`. The name is the same wherever the file lives.

## Features

One short program per feature, each printing what it does. Start with `quickstart`.

| Example | Shows |
|---|---|
| `quickstart` | Get a bundled lexer, analyze a word and a sentence, save and reload it |
| `words` | Everything on a `Word`: each `Kind`, parts, spans, lemmas, other readings, `detail` |
| `modes` | Hybrid against strict mode on words the grammar does not know |
| `split` | One sentence as words, morphemes, lemmas and model pieces |
| `tokenize` | The tokenizer on its own: classes and lossless spans |
| `search` | Lemma search keys and BM25 ranking with `Index` |
| `new_language` | A lexer from UniMorph tables, a word list or a hand-written spec |
| `learn_exceptions` | Learning Turkish harmony exceptions from raw text |
| `languages` | One sentence in each bundled language |
| `encoder` | The experimental factored encoder for language models |

Files: `features/`.

## Evaluation

Accuracy and speed harnesses. Their data is downloaded, never bundled.

| Example | Measures |
|---|---|
| `heldout` | Held-out UniMorph forms in hybrid mode, against `eval/heldout.baseline` |
| `treebank` | Part of speech and lemma on a UD treebank; learns `PREFER` rules |
| `regress` | English no-regression and throughput |

Files: `eval/`.

## Building the bundled languages

Each builder regenerates `data/<lang>.morph` from a hand-written grammar in `tools/<lang>/` and a third-party lexicon. The usage line and source are at the top of each file.

| Example | Writes | From |
|---|---|---|
| `build_english` | `data/english.morph` | ESDB |
| `build_turkish` | `data/turkish.morph` | Zemberek-NLP |
| `build_spanish` | `data/spanish.morph` | RLA-ES |
| `build_french` | `data/french.morph` | Grammalecte |
| `build_korean` | `data/korean.morph` | mecab-ko-dic |

Files: `build/`.
