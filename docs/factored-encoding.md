# Factored lexical encoding

Status: experimental. The encoder and decoder are built (`src/encoder/`,
hidden from the API docs). The grammar-driven generation mode and the model
comparison are not.

## Summary

BPE gives every frequent letter sequence an arbitrary ID. The model then has
to learn from scratch that "walked", " walk" and "Walk" are the same word.

This proposal replaces BPE with a **factored lexical encoding**. Each word,
number or punctuation mark takes one position in the sequence, and that
position carries separate factors: lemma, inflection, spelling variant, case
and the space before it. Words the grammar does not know fall back to subword
pieces.

The vocabulary is compiled ahead of time into a two-way table, so encoding and
decoding are table lookups at runtime. Today the table holds the inflected
forms found in a corpus, each analyzed by morph-fst. Generating every form of
a lemma from the grammar is planned (see [Plan](#plan)).

The project goal is one claim:

> On English, a model trained on factored lexical encoding reaches lower bits
> per byte than the same model trained on BPE, at equal parameters, data and
> compute.

Everything else is either a means to that claim or a side benefit of it.

## Why BPE falls short

- **One word, many IDs.** "walk", " walk", "Walk" and " Walk" are unrelated
  tokens. So are "walk" and "walked". The model spends capacity rediscovering
  facts that are simply true about English.
- **Splits ignore meaning.** BPE learns merges from frequency, so rare words
  are cut at arbitrary points ("refurb" + "ishments"), not at word structure.
- **Numbers are split inconsistently.** "1234" and "12345" are chopped
  differently, which hurts arithmetic.
- **Spelling is invisible.** A token hides its letters, which is why models
  miscount letters.
- **Unseen forms are hard.** A model that saw "refurbish" but never
  "refurbishments" has no shared unit linking the two.

## The encoding

Each slot is a tuple of factors:

| Factor | Holds | "Refurbished" | Size |
|---|---|---|---|
| Space | whitespace before the token: none, space, newline, blank line, tab | space | 5 |
| Case | lower, Title, UPPER | Title | 3 |
| Kind | word, clitic, digit group, punctuation run, space run, fallback piece | word | 6 |
| Lemma | base word | refurbish | `max_lemmas` (~50k) |
| Inflection | a combination of PL, 3SG, PAST, PTCP, PROG, CMP, SUP, POSS | PAST | as found in the corpus |
| Variant | which spelling when there are several (dreamed/dreamt, color/colour), most frequent first | 0 | up to 8 |
| Fallback | byte-level subword piece | — | 256 + merges (~8k) |

Lemma, inflection and variant belong to word tokens. The other kinds carry
their own value: a clitic's index, a digit group's value and length, a
punctuation run's index, a space run's length, or a piece ID.

The model's input for a slot is the sum of its factor embeddings.

Lexical rules that go beyond morphemes:

- Numbers split into groups of up to three digits, aligned from the right, so
  each group lines up with a thousands boundary: "12345" becomes 12 + 345.
  Leading zeros are kept ("007" is one group of length 3).
- Contractions split into their words: "don't" becomes do + n't, "it's"
  becomes it + 's.
- camelCase splits into words with no space between them: "fooBar" becomes
  foo + Bar, "HTTPServer" becomes HTTP + Server, "iPhone" becomes i + Phone.
- A punctuation run (`.`, `,`, `**`, `::`, `->`) is one unit, chosen from the
  up to 255 runs seen at least twice in training. A run outside that list, or
  one attached to a word that continues a fallback run, is spelled by pieces.
- Unknown words and anything still in mixed case go to fallback. A fallback
  run continues through punctuation and unknown words attached with no space, and through a known word only right after a code joiner
  (`/ \ . _ : @ # $ % = ~`). So "::" is one run, and paths and snake_case
  identifiers ("serde_json::to_string") are piece runs, while prose such as
  "(the" and "well-known" keeps its table words.
- Digits stuck to letters ("sha256", "0x1F", "v2") are fallback too.
- Whitespace that is not one of the five space values becomes a run of spaces
  or fallback pieces.

Version 1 covers inflection only, because tense and plural keep the word's
meaning. Derived words such as "refurbishment" stay whole lemmas. Splitting
them (re-, -ment) is tested separately, since derivation often changes meaning
("recover" is not "cover again").

**Why one slot per word matters.** Suffixes, case and the leading space ride
inside the slot instead of taking extra positions. GPT-2's BPE averages about
1.3 tokens per English word, so this encoding can match or beat BPE on
sequence length. On held-out session text it uses 0.222 tokens per byte,
against 0.243 for OpenAI's o200k BPE and 0.253–0.277 for BPEs trained on the
same text (see [Measured so far](#measured-so-far)). Only fallback words cost
several positions. Splitting words
into morpheme tokens instead would make sequences longer than BPE's, which is
why this design factors words rather than splitting them.

## Output side

Not built yet. This section designs the model side; the encoder above already
produces its inputs and targets.

### Factor order

A slot is predicted one factor at a time:

**space → case → kind → lemma → inflection → variant**

$$p(\text{slot}) = p(\text{space})\,p(\text{case}\mid\cdot)\,p(\text{kind}\mid\cdot)\,p(\text{lemma}\mid\cdot)\,p(\text{infl}\mid\cdot)\,p(\text{variant}\mid\cdot)$$

This is the chain rule, so it can express any joint distribution over slots.

- Space and case come first because they depend on context, not on the word.
  After a period a capital is likely before the word is chosen, as with BPE's
  " The".
- Kind routes the rest: a word, a clitic, a digit group, a punctuation run,
  a space run or a fallback piece.
- Lemma is the one large choice. Its ~50k-way head costs the same as BPE's
  50k vocabulary, and its weights can be tied to the lemma input embedding.
- Inflection and variant are small heads conditioned on the lemma.

Each later head reads the model's state plus the embeddings of the factors
already chosen. That is about five cheap head calls per slot, which is small
next to the transformer itself.

Training uses teacher forcing, and the loss is the sum of the factor losses.
That sum equals the slot's exact negative log-likelihood.

### Grammar masks

The table records which inflections each lemma allows (a ~30-bit set) and how
many variants each (lemma, inflection) pair has. At every factor step,
impossible options are masked to zero and the rest renormalized. Each slot's
probabilities then sum to 1 over real words. The model never wastes
probability on, or writes, a word that does not exist.

### The compiled table

`Encoder::build` makes the table from a word list, and `Encoder::from_text`
from running text:

1. Count each all-letter word, lowercased.
2. Analyze it with the lexer. Only words the grammar knows enter the table;
   guessed and unknown words go to fallback.
3. Split the analysis into a lemma (its stems) and an inflection (its
   inflection tags).
4. Keep the `max_lemmas` lemmas with the most occurrences.
5. Number the spellings of each (lemma, inflection) pair by frequency, up to
   8 variants.

Each surface word is paired with exactly one factor tuple.

- **Decode:** look up the surface for (lemma, inflection, variant), then apply
  case and space.
- **Encode:** lowercase the word and hash it. If it is in the table and its
  case is lower, Title or UPPER, emit its tuple; otherwise emit fallback
  pieces.
- **Lossless by construction.** The table is one-to-one, and anything outside
  it is spelled by fallback, so decode(encode(x)) = x for every input. It
  round-trips the held-out session corpus exactly. `decode` returns
  `None` for a token that names no table entry, digit group or piece.
- **Generalization (planned).** Once the table is generated from the grammar,
  the model can write inflected forms it never saw in training. The
  corpus-built table holds only forms the corpus contains.
- **Speed.** Runtime is hash and array lookups, plus a per-call memo of
  fallback runs. Encoding runs at 36 MB/s, against 37.6 MB/s for tiktoken's
  o200k on the same text, and building the table and pieces from 10 MB takes
  0.7 s (see [Measured so far](#measured-so-far)).

morph-fst's role is to **compile the vocabulary**. It is not a runtime
dependency of the model. Generating the table from the grammar instead of a
corpus needs one new capability in morph-fst: a build-time generation mode
that lists every surface form for a lemma and its tags. That is a public API change and needs approval before it is built.

### Fallback

Unknown words (names, typos, code) are spelled as byte-level subword pieces,
one position each. The vocabulary always holds all 256 bytes, so any input
encodes. Merges are learned BPE-style only on the text the table does not
cover, and no piece is longer than 24 bytes. A run's first piece carries the
space before it, and a run never crosses a space. There is no end marker: the
next token ends the run.

There is one leak: the model could spell a table word such as "walked" out of
pieces, which puts probability on a second encoding of the same string. There
are two ways to handle it:

- **Exact:** while pieces are being emitted, track them through an automaton
  of the table's surface words, and forbid ending the run whenever the pieces
  would spell a table word.
- **Cheap:** allow the leak and measure how much probability it wastes.

Start with the cheap option.

### Ambiguous spellings

"leaves" is leaf + plural or leave + 3rd person singular. The table keeps one
canonical tuple per spelling, the lexer's top-ranked reading, so the other reading is masked out on output.
The model must then learn to write that reading under the canonical tuple.
Accuracy is unaffected, but some meaning is lost. Scoring every reading
instead would grow exponentially with the number of ambiguous words in a
sentence. Keep canonical tuples. On the session corpus, 3.7% of word tokens
have a second reading under a different base word (see
[Measured so far](#measured-so-far)).

## Editability

Takehi et al. and the follow-up study "Weight-Space Programming" (arXiv
2611.09382) have a reasoning model edit another model's weights directly,
with no gradients. For example, one edit to Qwen3.5-0.8B changed 1,023 values
in a single MLP column. It steered the model away from reconsideration words
such as "Wait" and toward forward-progress words such as "Therefore", and
MATH-500 accuracy rose by 29 points.

The edits are built from token readout directions, and BPE makes those
directions messy:

- The edit for "Wait" had to merge the token IDs of four spellings: "Wait",
  " Wait", "wait" and " wait".
- Directions use only the first token of each word, so words that span
  several tokens are only partly covered.
- None of the edits reach inflected forms like "waited" or "waiting".

In a factored model, "wait" is **one lemma embedding**, whatever its case,
leading space or inflection. Case and space have their own factors. A
direction in lemma space therefore means one word in all its forms, and a
direction in inflection space means one grammatical feature across all words.

**Side claim, also testable:** a factored model is easier to inspect and to
edit than a BPE model of the same size. One test: repeat a
"suppress reconsideration" edit along the lemma direction in a factored model.
It should then reach every form of the word, which a BPE edit cannot.

## What "beat" means

### The measure: bits per byte

Per-token perplexity cannot be compared across tokenizers, because the units
differ. Use

$$\mathrm{BPB}_\tau = \frac{\sum_{x \in D} -\log_2 p_\theta(\tau(x))}{\sum_{x \in D} |x|_{\text{bytes}}}$$

This is a fair comparison because the encoding τ is one-to-one. That gives

$$\sum_x p_\theta(\tau(x)) \le \sum_t p_\theta(t) = 1,$$

so the model defines a valid probability over strings. Arithmetic coding then
turns BPB into a real code length per byte, in the same units for both
encodings. The masks above make the inequality tight for table words. Only
the fallback leak loosens it.

### The conditions

Let Δ = BPB(factored) − BPB(BPE). The factored encoding wins if Δ < 0 under
all three of these conditions:

1. **Same parameters and same training bytes.** This is the main test.
2. **Same compute.** Training cost is about 6 × parameters × positions. If one
   encoding uses fewer positions per byte, the other one gets extra steps
   until the FLOPs match. A win that disappears here came from compute, not
   from the encoding.
3. **Not noise.** Train at least 3 seeds per arm. Get a 95% confidence
   interval for Δ from a paired bootstrap over held-out documents
   (10,000 resamples). The upper end of the interval must be below 0, and |Δ|
   must exceed the spread between seeds.

### The slice where it should win

Measure BPB on held-out words whose lemma appeared in training but whose
inflected form did not. This is where a shared lemma should help most, and
where a loss would most clearly falsify the idea.

## Measured so far

A 40 MB corpus of Claude Code session text (prose, code and logs). Everything
is built from the first 10 MB, cut at a newline, and measured on the 30 MB
after it. Every tokenizer decodes the held-out text back exactly.

| Tokenizer | Vocabulary | Tokens per byte | Encode speed |
|---|---:|---:|---:|
| **Factored encoder** | 4,556 lemmas, 8,256 pieces | **0.222** | 36.0 MB/s |
| tiktoken o200k_base | 200k | 0.243 | 37.6 MB/s |
| tiktoken cl100k_base | 100k | 0.244 | 24.7 MB/s |
| Byte-level BPE, same 10 MB | 38.8k | 0.253 | |
| Byte-level BPE, same 10 MB | 32k | 0.254 | |
| Byte-level BPE, same 10 MB | 8k | 0.277 | |
| tiktoken gpt2 | 50k | 0.282 | 26.2 MB/s |

- The same-text BPEs were trained with HuggingFace `tokenizers` 0.23.3 and the
  GPT-2 byte-level pre-tokenizer. A 50k target stopped at 38.8k, because 10 MB
  has no more pairs frequent enough to merge.
- Speeds are single-threaded, from one run each; tiktoken is 0.14.0 with
  `encode_ordinary`. The same-text BPE speeds are left out: encoding 30 MB as
  one string is not representative of that library.
- The encoder's tokens are 56.8% words, 18.6% punctuation runs, 21.2%
  fallback pieces, 2.5% digit groups and 0.7% clitics. Most of the remaining
  fallback is code: identifiers, paths, URLs and hex ids (16.2% of tokens).
  Words the grammar only guesses (`Claude`, `API`) are 1.8%, and words it
  knows but the 10 MB never showed are 1.3%.
- Entering frequent unknown words as whole lemmas would cut fallback to
  16.5%, but it lengthens sequences to 0.226 tokens per byte: it breaks up
  piece runs such as `` `mcp__semantic-cache-mcp` ``. Limiting it to
  capitalized words gives 19.7% at 0.223. Neither is built.
- Tokens per byte measures sequence length only. Each encoder token carries
  several factors to predict, so it says nothing yet about bits per byte.

The encoder side is reproducible with
`cargo run --release --example encoder -- corpus.txt`, which uses the same split.

### Ambiguity rate

On the same split, every word token in the held-out 30 MB (3.78M tokens, 6,454
distinct forms) was checked against all the readings the English lexer gives
its spelling:

| Word tokens | Share | Forms |
|---|---:|---:|
| Unambiguous | 76.7% | |
| Same lemma, other inflection only ("walked": past or participle) | 9.4% | 1,190 |
| A reading with another lemma, any kind | 13.9% | 1,769 |
| …of which two different base words, one stem each | **3.7%** | 367 |

- Most of the 13.9% is the same word segmented another way (`user` as
  `use + er`, `report` as `re + port`). No meaning is lost there.
- The 3.7% is the real cost of canonical tuples. Most of it is a verb form
  beside a listed word: `running` (run + PROG or the adjective), `left`,
  `found`, `fixed`, `building`, `setting`. The rest are cases like `are` (be or
  the unit), `does` (do or doe + PL), and `should`/`would` beside
  shall/will + PAST.
- An -s form that is both a noun and a verb keeps N + PL over V + 3SG
  (`works`, `runs`, `uses`). Both readings share the lemma, so only the
  inflection is lost.

## Plan

Each step has a gate. Failing a gate stops the project or changes the design.

1. **Corpus and coverage.** Measure on a mixed English corpus of prose, code
   and logs (the user's Claude sessions are one source):
   - the share of slots that encode through the table rather than fallback;
   - slots per byte, compared with GPT-2 BPE;
   - the rate of cross-lemma ambiguous spellings.

   **Gate:** slots per byte is at or below BPE's, and table coverage is high
   enough that fallback does not dominate.

   **Done** ([Measured so far](#measured-so-far)). Slots per byte is 0.222,
   below every BPE measured (0.243 for o200k, 0.254 for a same-text BPE-32k).
   Fallback pieces are 21.2% of tokens, most of them code. Cross-lemma
   ambiguous spellings are 3.7% of word tokens.

2. **Generation mode in morph-fst.** Build-time listing of the surface forms
   for each lemma and tag set (needs API approval). Then compile the table for
   the top 50k lemmas.

   **Gate:** decode(encode(x)) = x on every line of the corpus.

   **Not built.** The encoder builds its table from the corpus instead. That
   table already passes the round-trip gate on the held-out corpus.

3. **Encoder and decoder speed.** Implement the hash and array lookups, plus
   the fallback piece trainer.

   **Gate:** throughput within 3× of tiktoken on the same text.

   **Passed.** Built in `src/encoder/`, encoding at 36 MB/s against 37.6 MB/s
   for tiktoken o200k on the same text.

4. **Small model comparison.** Train a GPT of about 20M parameters on about
   500 MB of English text: BPE-32k against the factored encoding, 3 seeds
   each.

   **Gate:** the three "beat" conditions, plus the unseen-inflection slice.

5. **Editability test.** Run the lemma-direction edit described under
   Editability on the trained factored model.

Steps 1 to 3 run on CPU. Step 4 needs a few GPU-hours per run, and GPU
availability on this machine has not been checked.

## Risks and prior work

**Risks, most serious first:**

- **Coverage.** Code, names and web noise may fall back so often that the
  advantage disappears. Step 1 measures this.
- **English is morphologically poor.** The overall gain may be small even if
  the idea is right. The unseen-inflection slice and the editability test are
  the backup evidence.
- **Training the factored heads.** Several conditioned heads may train less
  stably than one softmax. Mitigations are tied embeddings and a shared hidden
  state.
- **Ambiguity cost.** Canonical tuples hide one reading of words like
  "leaves". Measured at 3.7% of word tokens on the session corpus.

**Prior work:**

- Factored language models (Bilmes & Kirchhoff, 2003) and linguistic input
  features in translation (Sennrich & Haddow, 2016) used factors as inputs.
- Factored output for translation has also been tried.
- Bostrom & Durrett (2020) found that morphology-aligned segmentation beat BPE
  slightly in pretraining.

No published result shows a factored encoding beating BPE on bits per byte in
English pretraining. What is new here is the combination:

- lossless by construction, through a compiled one-to-one table;
- tokenizer-speed lookups;
- one slot per word;
- output masked by a grammar;
- a compute-matched bits-per-byte test.

**Open questions:**

- Should derived words (re-, -ment, -ness) be factored in version 2, and does
  doing so help or hurt BPB?
- What counts as a "word" in code-heavy text: identifiers, paths, URLs?
- Is 50k the right lemma count, or does a smaller table with a larger fallback
  vocabulary do better?
- Can the exact fallback mask be made cheap enough to use during training?
