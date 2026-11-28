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

morph-fst compiles the vocabulary ahead of time. It generates every inflected
form of a fixed lemma list into a two-way table, so encoding and decoding are
table lookups at runtime.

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
| Space | none, space, newline, other before the word | space | ~4 |
| Case | lower, Title, UPPER | Title | 3 |
| Kind | word, number digit, punctuation, fallback piece | word | 4 |
| Lemma | base word | refurbish | ~50k |
| Inflection | tense, number, degree, person | past | ~30 |
| Variant | which spelling when there are several (dreamed/dreamt, color/colour) | 0 | ~4 |
| Fallback | subword piece, with an end marker | — | ~8k |

The model's input for a slot is the sum of its factor embeddings.

Lexical rules that go beyond morphemes:

- Numbers are written one digit per slot.
- Contractions split into their words: "don't" becomes do + n't.
- camelCase and snake_case identifiers split into words with a join flag.
- Punctuation gets its own slot.
- Mixed case ("iPhone") and anything else the factors can't express go to
  fallback.

Version 1 covers inflection only, because tense and plural keep the word's
meaning. Derived words such as "refurbishment" stay whole lemmas. Splitting
them (re-, -ment) is tested separately, since derivation often changes meaning
("recover" is not "cover again").

**Why one slot per word matters.** Suffixes, case and the leading space ride
inside the slot instead of taking extra positions. GPT-2's BPE averages about
1.3 tokens per English word, so this encoding can match or beat BPE on
sequence length. Only fallback words cost several positions. Splitting words
into morpheme tokens instead would make sequences longer than BPE's, which is
why this design factors words rather than splitting them.

## Output side

### Factor order

A slot is predicted one factor at a time:

**space → case → kind → lemma → inflection → variant**

$$p(\text{slot}) = p(\text{space})\,p(\text{case}\mid\cdot)\,p(\text{kind}\mid\cdot)\,p(\text{lemma}\mid\cdot)\,p(\text{infl}\mid\cdot)\,p(\text{variant}\mid\cdot)$$

This is the chain rule, so it can express any joint distribution over slots.

- Space and case come first because they depend on context, not on the word.
  After a period a capital is likely before the word is chosen, as with BPE's
  " The".
- Kind routes the rest: a word, a digit, punctuation or a fallback piece.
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

Ahead of time, morph-fst generates every inflected form of the lemma list.
That includes forms never seen in any corpus. The result is a few hundred
thousand surface words, each paired with exactly one factor tuple.

- **Decode:** look up the surface for (lemma, inflection, variant), then apply
  case and space.
- **Encode:** hash the surface word. If it is in the table, emit its tuple;
  otherwise emit fallback pieces.
- **Lossless by construction.** The table is one-to-one, and anything outside
  it is spelled by fallback, so decode(encode(x)) = x for every input.
- **Generalization.** The model can write inflected forms it never saw in
  training, because the grammar put them in the table.
- **Speed.** Runtime is hash and array lookups, so speed in the same class as
  tiktoken is realistic. This still has to be measured.

morph-fst's role is to **compile the vocabulary from a grammar**. It is not a
runtime dependency of the model. This needs one new capability in morph-fst: a
build-time generation mode that lists every surface form for a lemma and its
tags. That is a public API change and needs approval before it is built.

### Fallback

Unknown words (names, typos, code) are spelled as subword pieces, one position
each, closed by an end marker. The piece vocabulary is trained only on text
the table does not cover.

There is one leak: the model could spell a table word such as "walked" out of
pieces, which puts probability on a second encoding of the same string. There
are two ways to handle it:

- **Exact:** while pieces are being emitted, track them through an automaton
  of the table's surface words, and mask the end marker whenever the pieces
  would complete a table word.
- **Cheap:** allow the leak and measure how much probability it wastes.

Start with the cheap option.

### Ambiguous spellings

"leaves" is leaf + plural or leave + 3rd person singular. The table keeps one
canonical tuple per spelling, so the other reading is masked out on output.
The model must then learn to write that reading under the canonical tuple.
Accuracy is unaffected, but some meaning is lost. Scoring every reading
instead would grow exponentially with the number of ambiguous words in a
sentence. Keep canonical tuples, and measure how often English text hits a
cross-lemma ambiguity.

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

## Plan

Each step has a gate. Failing a gate stops the project or changes the design.

1. **Corpus and coverage.** Measure on a mixed English corpus of prose, code
   and logs (the user's Claude sessions are one source):
   - the share of slots that encode through the table rather than fallback;
   - slots per byte, compared with GPT-2 BPE;
   - the rate of cross-lemma ambiguous spellings.

   **Gate:** slots per byte is at or below BPE's, and table coverage is high
   enough that fallback does not dominate.

2. **Generation mode in morph-fst.** Build-time listing of the surface forms
   for each lemma and tag set (needs API approval). Then compile the table for
   the top 50k lemmas.

   **Gate:** decode(encode(x)) = x on every line of the corpus.

3. **Encoder and decoder speed.** Implement the hash and array lookups, plus
   the fallback piece trainer.

   **Gate:** throughput within 3× of tiktoken on the same text.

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
  advantage disappears. Step 1 measures this before anything else is built.
- **English is morphologically poor.** The overall gain may be small even if
  the idea is right. The unseen-inflection slice and the editability test are
  the backup evidence.
- **Training the factored heads.** Several conditioned heads may train less
  stably than one softmax. Mitigations are tied embeddings and a shared hidden
  state.
- **Ambiguity cost.** Canonical tuples hide one reading of words like
  "leaves". Step 1 measures how often this happens.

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
