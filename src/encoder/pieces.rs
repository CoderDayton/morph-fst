use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

pub(crate) type Map<K, V> = HashMap<K, V, BuildHasherDefault<Mix>>;

#[derive(Default)]
pub(crate) struct Mix(u64);

impl Hasher for Mix {
    fn finish(&self) -> u64 {
        let mut z = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut b = [0u8; 8];
            b[..c.len()].copy_from_slice(c);
            self.write_u64(u64::from_le_bytes(b));
        }
    }
    fn write_u32(&mut self, i: u32) {
        self.0 = self.0.rotate_left(32) ^ u64::from(i);
    }
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

pub const BYTES: u32 = 256;
pub const MAX_PIECE: usize = 24;
pub const CHUNK: usize = 256;

type Pair = (u32, u32);

#[derive(Clone, Debug)]
pub struct Pieces {
    vocab: Vec<Vec<u8>>,
    ranks: Map<Pair, u32>,
}

impl Default for Pieces {
    fn default() -> Self {
        Pieces { vocab: (0..=255u8).map(|b| vec![b]).collect(), ranks: Map::default() }
    }
}

impl Pieces {
    pub fn train<I, S>(units: I, merges: usize, max_units: usize) -> Pieces
    where
        I: IntoIterator<Item = S>,
        S: AsRef<[u8]>,
    {
        let mut counts: Map<Vec<u8>, u64> = Map::default();
        for u in units {
            for chunk in u.as_ref().chunks(CHUNK) {
                if chunk.len() > 1 {
                    *counts.entry(chunk.to_vec()).or_default() += 1;
                }
            }
        }
        let mut ranked: Vec<(Vec<u8>, u64)> = counts.into_iter().collect();
        ranked.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        ranked.truncate(max_units);

        let mut p = Pieces::default();
        let mut words: Vec<(Vec<u32>, u64)> =
            ranked.into_iter().map(|(w, n)| (w.into_iter().map(u32::from).collect(), n)).collect();
        let mut pair_count: Map<Pair, u64> = Map::default();
        let mut holders: Map<Pair, Vec<usize>> = Map::default();
        for (k, (w, n)) in words.iter().enumerate() {
            for pair in w.windows(2).map(|x| (x[0], x[1])) {
                *pair_count.entry(pair).or_default() += n;
                holders.entry(pair).or_default().push(k);
            }
        }
        let mut heap: BinaryHeap<(u64, Reverse<Pair>)> = pair_count.iter().map(|(&pr, &n)| (n, Reverse(pr))).collect();
        let mut stamp = vec![usize::MAX; words.len()];
        let mut touched: Vec<Pair> = Vec::new();

        while p.ranks.len() < merges {
            let Some((n, Reverse(pair))) = heap.pop() else { break };
            let now = pair_count.get(&pair).copied().unwrap_or(0);
            if n != now {
                if now > 0 {
                    heap.push((now, Reverse(pair)));
                }
                continue;
            }
            if n < 2 {
                break;
            }
            let joined = [p.vocab[pair.0 as usize].as_slice(), p.vocab[pair.1 as usize].as_slice()].concat();
            if joined.len() > MAX_PIECE {
                pair_count.remove(&pair);
                continue;
            }
            let id = p.vocab.len() as u32;
            let round = p.ranks.len();
            p.ranks.insert(pair, round as u32);
            p.vocab.push(joined);
            for k in holders.remove(&pair).unwrap_or_default() {
                if stamp[k] == round {
                    continue;
                }
                stamp[k] = round;
                let (w, weight) = &mut words[k];
                if !w.windows(2).any(|x| (x[0], x[1]) == pair) {
                    continue;
                }
                for old in w.windows(2).map(|x| (x[0], x[1])) {
                    if let Some(c) = pair_count.get_mut(&old) {
                        *c = c.saturating_sub(*weight);
                    }
                }
                *w = merge(w, pair, id);
                for new in w.windows(2).map(|x| (x[0], x[1])) {
                    *pair_count.entry(new).or_default() += *weight;
                    if new.0 == id || new.1 == id {
                        holders.entry(new).or_default().push(k);
                        touched.push(new);
                    }
                }
            }
            pair_count.remove(&pair);
            touched.sort_unstable();
            touched.dedup();
            for new in touched.drain(..) {
                if let Some(&c) = pair_count.get(&new) {
                    heap.push((c, Reverse(new)));
                }
            }
        }
        p
    }

    pub fn len(&self) -> usize {
        self.vocab.len()
    }

    pub fn is_empty(&self) -> bool {
        self.vocab.is_empty()
    }

    pub fn piece(&self, id: u32) -> Option<&[u8]> {
        self.vocab.get(id as usize).map(Vec::as_slice)
    }

    pub fn encode(&self, bytes: &[u8], out: &mut Vec<u32>) {
        let mut sym: Vec<u32> = Vec::with_capacity(CHUNK);
        let mut next: Vec<usize> = Vec::with_capacity(CHUNK);
        let mut prev: Vec<usize> = Vec::with_capacity(CHUNK);
        let mut heap: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::new();
        for chunk in bytes.chunks(CHUNK) {
            let n = chunk.len();
            sym.clear();
            sym.extend(chunk.iter().map(|&b| u32::from(b)));
            next.clear();
            next.extend(1..=n);
            prev.clear();
            prev.extend((0..n).map(|i| i.wrapping_sub(1)));
            heap.clear();
            for i in 1..n {
                if let Some(&r) = self.ranks.get(&(sym[i - 1], sym[i])) {
                    heap.push(Reverse((r, i - 1)));
                }
            }
            while let Some(Reverse((r, i))) = heap.pop() {
                let j = next[i];
                if sym[i] == u32::MAX || j >= n || self.ranks.get(&(sym[i], sym[j])) != Some(&r) {
                    continue;
                }
                sym[i] = BYTES + r;
                sym[j] = u32::MAX;
                next[i] = next[j];
                if next[i] < n {
                    prev[next[i]] = i;
                    if let Some(&r) = self.ranks.get(&(sym[i], sym[next[i]])) {
                        heap.push(Reverse((r, i)));
                    }
                }
                let p = prev[i];
                if p < n {
                    if let Some(&r) = self.ranks.get(&(sym[p], sym[i])) {
                        heap.push(Reverse((r, p)));
                    }
                }
            }
            out.extend(sym.iter().copied().filter(|&s| s != u32::MAX));
        }
    }
}

fn merge(w: &[u32], pair: Pair, id: u32) -> Vec<u32> {
    let mut out = Vec::with_capacity(w.len());
    let mut i = 0;
    while i < w.len() {
        if i + 1 < w.len() && (w[i], w[i + 1]) == pair {
            out.push(id);
            i += 2;
        } else {
            out.push(w[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(p: &Pieces, s: &str) -> Vec<String> {
        let mut ids = Vec::new();
        p.encode(s.as_bytes(), &mut ids);
        ids.iter().map(|&i| String::from_utf8_lossy(p.piece(i).unwrap_or_default()).into_owned()).collect()
    }

    const MERGES: usize = 200;

    fn corpus() -> Vec<&'static str> {
        let mut c = Vec::new();
        for _ in 0..50 {
            c.extend(["blorfing", "blorfed", "::", "->", "();", "iPhone", "serde_json"]);
        }
        c
    }

    #[test]
    fn frequent_residue_becomes_one_piece() {
        let p = Pieces::train(corpus(), MERGES, 1000);
        assert_eq!(pieces(&p, "::"), ["::"]);
        assert_eq!(pieces(&p, "iPhone"), ["iPhone"]);
        assert_eq!(pieces(&p, "blorf").concat(), "blorf");
        assert!(pieces(&p, "blorfing").len() <= 2);
    }

    #[test]
    fn any_bytes_encode_and_join_back() {
        let p = Pieces::train(corpus(), MERGES, 1000);
        let long = "x".repeat(10_000);
        for s in ["", "\u{1F600}", "日本語テキスト", "blorfzzz->::", long.as_str()] {
            let mut ids = Vec::new();
            p.encode(s.as_bytes(), &mut ids);
            let back: Vec<u8> = ids.iter().flat_map(|&i| p.piece(i).unwrap_or_default().to_vec()).collect();
            assert_eq!(back, s.as_bytes());
        }
    }

    fn slow(p: &Pieces, bytes: &[u8]) -> Vec<u32> {
        let mut out = Vec::new();
        for chunk in bytes.chunks(CHUNK) {
            let mut w: Vec<u32> = chunk.iter().map(|&b| u32::from(b)).collect();
            while let Some((r, pair)) =
                w.windows(2).filter_map(|x| p.ranks.get(&(x[0], x[1])).map(|&r| (r, (x[0], x[1])))).min()
            {
                w = merge(&w, pair, BYTES + r);
            }
            out.extend(w);
        }
        out
    }

    #[test]
    fn fast_encode_matches_the_reference_merge() {
        let p = Pieces::train(corpus(), MERGES, 1000);
        let alphabet = b"blorfingd:->();iPhone_sejaaa ";
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        for len in [0, 1, 2, 3, 17, 255, 256, 257, 700] {
            for _ in 0..40 {
                let s: Vec<u8> = (0..len)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        alphabet[(seed % alphabet.len() as u64) as usize]
                    })
                    .collect();
                let mut fast = Vec::new();
                p.encode(&s, &mut fast);
                assert_eq!(fast, slow(&p, &s), "{:?}", String::from_utf8_lossy(&s));
            }
        }
    }

    #[test]
    fn training_is_deterministic() {
        let a = Pieces::train(corpus(), MERGES, 1000);
        let b = Pieces::train(corpus(), MERGES, 1000);
        assert_eq!(a.vocab, b.vocab);
        assert!(a.len() > 256);
    }

    #[test]
    fn pieces_stay_short() {
        let units = vec!["a".repeat(MERGES); 20];
        let p = Pieces::train(units, 100, 10);
        assert!((0..p.len() as u32).all(|i| p.piece(i).is_some_and(|x| x.len() <= MAX_PIECE)));
    }
}
