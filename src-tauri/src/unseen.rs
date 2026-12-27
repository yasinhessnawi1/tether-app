//! What a text can hold that nobody sees: the one list for all of Rust. `src/unseen.test.ts` reads it and compares
//! each character with the page's own list, so change both together.

/// Control characters, text that runs backwards, and what looks like nothing or like a plain space. A line break
/// and a tab are what they look like.
#[rustfmt::skip]
const RANGES: &[(u32, u32)] = &[
    (0x0, 0x8), (0xb, 0x1f), (0x7f, 0xa0), (0xad, 0xad), (0x34f, 0x34f), (0x600, 0x605), (0x61c, 0x61c), (0x6dd, 0x6dd),
    (0x70f, 0x70f), (0x890, 0x891), (0x8e2, 0x8e2), (0x115f, 0x1160), (0x1680, 0x1680), (0x17b4, 0x17b5), (0x180b, 0x180f),
    (0x2000, 0x200f), (0x2028, 0x202f), (0x205f, 0x206f), (0x3000, 0x3000), (0x3164, 0x3164), (0xe000, 0xf8ff),
    (0xfe00, 0xfe0f), (0xfeff, 0xfeff), (0xffa0, 0xffa0), (0xfff0, 0xfffb), (0x110bd, 0x110bd), (0x110cd, 0x110cd),
    (0x13430, 0x1343f), (0x1bca0, 0x1bca3), (0x1d173, 0x1d17a), (0xe0000, 0xe0fff), (0xf0000, 0xffffd), (0x100000, 0x10fffd),
];

pub fn is_unseen(c: char) -> bool {
    let c = c as u32;
    RANGES.binary_search_by(|(from, to)| if *to < c { std::cmp::Ordering::Less } else if *from > c { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Equal }).is_ok()
}

/// Before the sign that gives an emoji its colours.
fn is_emoji(c: char) -> bool {
    matches!(c, '\u{a9}' | '\u{ae}' | '\u{203c}' | '\u{2049}' | '\u{2122}' | '\u{2139}' | '\u{2194}'..='\u{21aa}' | '\u{231a}'..='\u{23ff}' | '\u{24c2}' | '\u{25aa}'..='\u{27bf}' | '\u{2934}' | '\u{2935}' | '\u{2b05}'..='\u{2b55}' | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}' | '\u{1f000}'..='\u{1faff}')
}

/// Shows what cannot be seen, as in "<U+202E>".
pub fn visible(s: &str) -> String {
    let (mut out, mut before, mut all) = (String::with_capacity(s.len()), '\0', s.chars().peekable());
    while let Some(c) = all.next() {
        let key = matches!(before, '0'..='9' | '#' | '*') && all.peek() == Some(&'\u{20e3}');
        if is_unseen(c) && !(c == '\u{fe0f}' && (is_emoji(before) || key)) {
            out += &format!("<U+{:04X}>", c as u32);
        } else {
            out.push(c);
        }
        before = c;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_sees_is_shown() {
        assert!(RANGES.windows(2).all(|w| w[0].1 < w[1].0) && RANGES.iter().all(|(from, to)| from <= to), "in order");
        assert_eq!(visible("a\u{202e}b\u{e0100}c\u{34f}d\u{a0}\u{0}"), "a<U+202E>b<U+E0100>c<U+034F>d<U+00A0><U+0000>");
        for same in ["bær på åker, én", "bær på a\u{30a}ker, e\u{301}n\n\tx", "\u{2764}\u{fe0f} 1\u{fe0f}\u{20e3} \u{1f469}\u{1f3fd}", "日本 हिन्दी"] {
            assert_eq!(visible(same), same);
        }
        assert_eq!(visible("a\u{fe0f}1\u{fe0f}"), "a<U+FE0F>1<U+FE0F>");
        assert_eq!(visible("\u{2764}\u{fe0f}\u{fe0f}"), "\u{2764}\u{fe0f}<U+FE0F>");
    }
}
