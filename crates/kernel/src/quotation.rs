//! Explicit quote lines used by chat and the draft editor. A quote is a reference,
//! even when it was the owner who included it in a message.

#[derive(Debug, PartialEq, Eq)]
pub struct Block<'a> {
    pub text: &'a str,
    pub quoted: bool,
}

/// Preserve the original slices and line endings. Only an explicit marker quotes a line.
/// A following question belongs to the author even without a blank line in between.
pub fn blocks(text: &str) -> Vec<Block<'_>> {
    if !text.contains('>') {
        return vec![Block { text, quoted: false }];
    }
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    let mut fence = None;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let end = rest.find(['\r', '\n', '\u{2028}', '\u{2029}']).unwrap_or(rest.len());
        let line = rest[..end].trim_start();
        let next = at
            + end
            + if rest[end..].starts_with("\r\n") {
                2
            } else {
                rest[end..].chars().next().map_or(0, char::len_utf8)
            };

        // A completed code sample is literal. An unfinished fence earlier in a draft
        // must not swallow the comparison subsequently appended by the quote button.
        if let Some(delimiter @ ('`' | '~')) = line.chars().next() {
            let n = line.chars().take_while(|c| *c == delimiter).count();
            if n >= 3 {
                match fence {
                    None => fence = Some((delimiter, n, ranges.len())),
                    Some((c, len, before)) if delimiter == c && n >= len && line[n..].trim().is_empty() => {
                        ranges.truncate(before);
                        fence = None;
                    }
                    _ => {}
                }
            }
        }
        // Preserve common comparisons such as ">100" and ">= 5". The app always inserts
        // a space after the marker, including for purely numeric quoted cells.
        if let Some(body) = line.strip_prefix('>')
            && !body.starts_with('=')
            && !body.starts_with(char::is_numeric)
        {
            if let Some(last) = ranges.last_mut().filter(|r| r.end == at) {
                last.end = next;
            } else {
                ranges.push(at..next);
            }
        }
        at = next;
    }
    let mut out = vec![];
    let mut start = 0;
    for range in ranges {
        if range.start > start {
            out.push(Block { text: &text[start..range.start], quoted: false });
        }
        start = range.end;
        out.push(Block { text: &text[range], quoted: true });
    }
    if start < text.len() {
        out.push(Block { text: &text[start..], quoted: false });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_quote_lines_are_references() {
        for eol in ["\n", "\r\n", "\r", "\u{2028}", "\u{2029}"] {
            let quote = ["> 5", ">", "  >> nested", ">part", ""].join(eol);
            let start = format!("Is A > B?{eol}");
            let text = format!("{start}{quote}My own words.");
            assert_eq!(
                blocks(&text),
                vec![
                    Block { text: &start, quoted: false },
                    Block { text: &quote, quoted: true },
                    Block { text: "My own words.", quoted: false },
                ]
            );
        }
    }

    #[test]
    fn literal_examples_and_operators_remain_intact() {
        let own = "units > 9\n>= 2\n>100\n````sh\n> target\n```\n````\n~~~\n> example\n~~~";
        assert_eq!(blocks(own), vec![Block { text: own, quoted: false }]);
        let draft = "```text\n\n> quote\n> \n> still quoted\n\nDo this next.";
        assert_eq!(blocks(draft)[1], Block { text: "> quote\n> \n> still quoted\n", quoted: true });
    }
}
