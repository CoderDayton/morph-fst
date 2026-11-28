use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Space {
    None,
    Space,
    Newline,
    Paragraph,
    Tab,
}

impl Space {
    pub fn text(self) -> &'static str {
        match self {
            Space::None => "",
            Space::Space => " ",
            Space::Newline => "\n",
            Space::Paragraph => "\n\n",
            Space::Tab => "\t",
        }
    }

    fn of(run: &str) -> Option<Space> {
        Some(match run {
            "" => Space::None,
            " " => Space::Space,
            "\n" => Space::Newline,
            "\n\n" => Space::Paragraph,
            "\t" => Space::Tab,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Case {
    Lower,
    Title,
    Upper,
    Mixed,
}

impl Case {
    pub fn apply(self, lower: &str) -> String {
        match self {
            Case::Lower | Case::Mixed => lower.to_string(),
            Case::Upper => lower.to_uppercase(),
            Case::Title => {
                let mut c = lower.chars();
                c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Word,
    Clitic,
    Digit,
    Punct,
    Whitespace,
}

pub const MAX_RUN: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub space: Space,
    pub kind: Kind,
    pub case: Case,
    pub span: Range<usize>,
}

const CLITICS: [&str; 6] = ["s", "re", "ll", "ve", "d", "m"];

pub fn slots(text: &str) -> Vec<Slot> {
    let mut out = Vec::with_capacity(text.len() / 4);
    let mut space = Space::None;
    let mut i = 0;
    while let Some(c) = text[i..].chars().next() {
        if c.is_whitespace() {
            let end = run_end(text, i, char::is_whitespace);
            match Space::of(&text[i..end]).filter(|_| end < text.len()) {
                Some(s) => space = s,
                None => {
                    whitespace(text, i..end, &mut out);
                    space = Space::None;
                }
            }
            i = end;
            continue;
        }
        if c.is_alphabetic() {
            i = word(text, i, space, &mut out);
        } else {
            let end = i + c.len_utf8();
            let kind = if c.is_ascii_digit() { Kind::Digit } else { Kind::Punct };
            out.push(Slot { space, kind, case: Case::Lower, span: i..end });
            i = end;
        }
        space = Space::None;
    }
    out
}

pub fn surface(text: &str, slots: &[Slot]) -> String {
    let mut out = String::with_capacity(text.len());
    for s in slots {
        out.push_str(s.space.text());
        out.push_str(&text[s.span.clone()]);
    }
    out
}

fn run_end(text: &str, from: usize, keep: impl Fn(char) -> bool) -> usize {
    text[from..]
        .char_indices()
        .find(|&(_, c)| !keep(c))
        .map_or(text.len(), |(k, _)| from + k)
}

fn whitespace(text: &str, run: Range<usize>, out: &mut Vec<Slot>) {
    let mut a = run.start;
    while a < run.end {
        let mut b = (a + MAX_RUN).min(run.end);
        while !text.is_char_boundary(b) {
            b -= 1;
        }
        out.push(Slot { space: Space::None, kind: Kind::Whitespace, case: Case::Lower, span: a..b });
        a = b;
    }
}

fn word(text: &str, from: usize, space: Space, out: &mut Vec<Slot>) -> usize {
    let end = run_end(text, from, char::is_alphabetic);
    let (stem_end, clitic) = match clitic(text, from, end) {
        Some((cut, stop)) => (cut, Some(cut..stop)),
        None => (end, None),
    };
    for (k, piece) in camel(text, from, stem_end).into_iter().enumerate() {
        let case = case_of(&text[piece.clone()]);
        let space = if k == 0 { space } else { Space::None };
        out.push(Slot { space, kind: Kind::Word, case, span: piece });
    }
    match clitic {
        Some(span) => {
            let case = case_of(&text[span.clone()]);
            let stop = span.end;
            out.push(Slot { space: Space::None, kind: Kind::Clitic, case, span });
            stop
        }
        None => end,
    }
}

fn clitic(text: &str, from: usize, end: usize) -> Option<(usize, usize)> {
    let mark = text[end..].chars().next().filter(|&c| c == '\'' || c == '\u{2019}')?;
    let after = end + mark.len_utf8();
    let stop = run_end(text, after, |c| c.is_ascii_alphabetic());
    if text[stop..].chars().next().is_some_and(char::is_alphanumeric) {
        return None;
    }
    let tail = text[after..stop].to_ascii_lowercase();
    let stem = &text[from..end];
    if tail == "t" && stem.len() > 1 && stem.ends_with(['n', 'N']) {
        return Some((end - 1, stop));
    }
    CLITICS.contains(&tail.as_str()).then_some((end, stop))
}

fn camel(text: &str, from: usize, end: usize) -> Vec<Range<usize>> {
    let chars: Vec<(usize, char)> = text[from..end].char_indices().map(|(k, c)| (from + k, c)).collect();
    let mut cuts = vec![from];
    for k in 1..chars.len() {
        let (prev, cur) = (chars[k - 1].1, chars[k].1);
        let next_lower = chars.get(k + 1).is_some_and(|&(_, n)| n.is_lowercase());
        if cur.is_uppercase() && (prev.is_lowercase() || (prev.is_uppercase() && next_lower)) {
            cuts.push(chars[k].0);
        }
    }
    cuts.push(end);
    cuts.windows(2).filter(|w| w[0] < w[1]).map(|w| w[0]..w[1]).collect()
}

pub fn case_of(s: &str) -> Case {
    let mut letters = s.chars().filter(|c| c.is_alphabetic());
    let Some(first) = letters.next() else {
        return Case::Lower;
    };
    let (mut upper, mut lower) = (0usize, 0usize);
    for c in letters {
        upper += usize::from(c.is_uppercase());
        lower += usize::from(c.is_lowercase());
    }
    match (first.is_uppercase(), upper, lower) {
        (false, 0, _) => Case::Lower,
        (true, 0, _) => Case::Title,
        (true, _, 0) => Case::Upper,
        _ => Case::Mixed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(s: &str) -> Vec<(&str, Kind, Space, Case)> {
        slots(s).into_iter().map(|x| (&s[x.span.clone()], x.kind, x.space, x.case)).collect()
    }

    #[test]
    fn slots_join_back_into_the_text() {
        let long = " ".repeat(100);
        let cases = [
            "",
            " ",
            "Hello, world!\n\nThe 1234 dogs don't run.",
            "  indented\n    code_here(fooBar, HTTPServer);\t\r\n",
            "naïve café — 東京 ü\u{2019}s it\u{2019}s",
            "trailing space \n",
            "can't won't I'm they're y'all'd it'sx",
            &long,
        ];
        for text in cases {
            assert_eq!(surface(text, &slots(text)), text, "{text:?}");
        }
    }

    #[test]
    fn words_fold_space_and_case() {
        assert_eq!(
            texts("The Dogs RUN"),
            [
                ("The", Kind::Word, Space::None, Case::Title),
                ("Dogs", Kind::Word, Space::Space, Case::Title),
                ("RUN", Kind::Word, Space::Space, Case::Upper),
            ]
        );
    }

    #[test]
    fn contractions_digits_and_identifiers_split() {
        let words: Vec<&str> = texts("don't 42 fooBar HTTPServer it's").iter().map(|t| t.0).collect();
        assert_eq!(words, ["do", "n't", "4", "2", "foo", "Bar", "HTTP", "Server", "it", "'s"]);
    }

    #[test]
    fn odd_whitespace_gets_its_own_slot() {
        let k: Vec<Kind> = texts("a   b").iter().map(|t| t.1).collect();
        assert_eq!(k, [Kind::Word, Kind::Whitespace, Kind::Word]);
    }

    #[test]
    fn case_is_read_and_reapplied() {
        assert_eq!(case_of("iPhone"), Case::Mixed);
        assert_eq!(case_of("I"), Case::Title);
        assert_eq!(Case::Title.apply("walked"), "Walked");
        assert_eq!(Case::Upper.apply("walked"), "WALKED");
    }
}
