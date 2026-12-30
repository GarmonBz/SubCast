//! Turns show notes into paragraphs of plain and linked text. Publishers send anything from plain
//! text to whole web pages, so nothing is trusted: unknown tags are dropped and scripts skipped.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Piece {
    pub text: String,
    pub bold: bool,
    pub link: Option<String>,
}

/// Before an item of a list.
const POINT: &str = "•  ";

pub type Paragraph = Vec<Piece>;

pub fn paragraphs(source: &str) -> Vec<Paragraph> {
    let is_html = ["</", "/>", "<br", "<p>"]
        .iter()
        .any(|t| source.contains(t));
    let mut out = Reader::default();
    let mut rest = source;
    while !rest.is_empty() {
        let start = rest.find('<').filter(|_| is_html);
        let (words, tail) = rest.split_at(start.unwrap_or(rest.len()));
        out.words(words, is_html);
        let Some(end) = tail.find('>') else { break };
        let tag = &tail[1..end];
        rest = &tail[end + 1..];
        let (closing, tag) = match tag.strip_prefix('/') {
            Some(tag) => (true, tag),
            None => (false, tag),
        };
        let name = tag.split([' ', '/', '\n', '\t']).next().unwrap_or_default();
        match name.to_ascii_lowercase().as_str() {
            "br" | "p" | "div" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr"
            | "blockquote" | "hr" => {
                out.end();
                out.bold =
                    !closing && name.len() == 2 && name.starts_with(['h', 'H']) && name != "hr";
            }
            "li" => {
                out.end();
                out.now.clear();
                if !closing {
                    out.push(POINT);
                }
            }
            "b" | "strong" => out.bold = !closing,
            "a" => out.link = (!closing).then(|| href(tag)).flatten(),
            skipped @ ("script" | "style") if !closing => {
                let close = format!("</{skipped}");
                rest = rest.find(&close).map_or("", |at| &rest[at..]);
            }
            _ => {}
        }
    }
    out.end();
    out.done
}

/// The same text without links or paragraphs, for short previews.
pub fn plain(source: &str) -> String {
    let all = paragraphs(source);
    let lines = all
        .iter()
        .map(|p| p.iter().map(|x| x.text.as_str()).collect::<String>());
    lines.collect::<Vec<_>>().join(" ")
}

#[derive(Default)]
struct Reader {
    done: Vec<Paragraph>,
    now: Paragraph,
    bold: bool,
    link: Option<String>,
}

impl Reader {
    fn words(&mut self, words: &str, is_html: bool) {
        let words = html_escape::decode_html_entities(words);
        if is_html {
            // Line breaks in HTML mean nothing more than a space.
            let mut joined = words.split_whitespace().collect::<Vec<_>>().join(" ");
            if words.starts_with(char::is_whitespace) && !self.now.is_empty() {
                joined.insert(0, ' ');
            }
            if words.ends_with(char::is_whitespace) && !joined.ends_with(' ') {
                joined.push(' ');
            }
            self.push(&joined);
        } else {
            for line in words.lines() {
                self.push(line.trim());
                self.end();
            }
        }
    }

    /// Adds text, turning bare web addresses into links.
    fn push(&mut self, mut text: &str) {
        while self.link.is_none() {
            let starts = ["https://", "http://"];
            let Some(at) = starts.iter().filter_map(|s| text.find(s)).min() else {
                break;
            };
            let end = text[at..]
                .find(char::is_whitespace)
                .map_or(text.len(), |n| at + n);
            let url = text[at..end].trim_end_matches(['.', ',', ')', ';', ':', '!', '?']);
            self.piece(&text[..at], None);
            self.piece(url, Some(url.to_owned()));
            text = &text[at + url.len()..];
        }
        self.piece(text, self.link.clone());
    }

    fn piece(&mut self, text: &str, link: Option<String>) {
        if !text.is_empty() {
            self.now.push(Piece {
                text: text.to_owned(),
                bold: self.bold,
                link,
            });
        }
    }

    fn end(&mut self) {
        // A paragraph within an item goes beside its point.
        let blank = |p: &Piece| p.text.trim().is_empty();
        if self.now.first().is_some_and(|p| p.text == POINT) && self.now[1..].iter().all(blank) {
            self.now.truncate(1);
            return;
        }
        let paragraph = std::mem::take(&mut self.now);
        if paragraph.iter().any(|p| !p.text.trim().is_empty()) {
            self.done.push(paragraph);
        }
    }
}

fn href(tag: &str) -> Option<String> {
    let at = tag.to_ascii_lowercase().find("href=")? + 5;
    let value = &tag[at..];
    let quote = value.chars().next()?;
    let url = if quote == '"' || quote == '\'' {
        value[1..].split(quote).next()?
    } else {
        value.split_whitespace().next()?
    };
    Some(html_escape::decode_html_entities(url).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_become_paragraphs_with_links() {
        let notes = "<p>Tom &amp; <b>Jo</b> on\n trains. <a class='x' href=\"https://a.test/?q=1&amp;r=2\">Tickets</a></p>\
            <script>alert('</p>')</script><ul><li>One<li>https://b.test/x.</ul>";
        let all = paragraphs(notes);
        let lines: Vec<String> = all
            .iter()
            .map(|p| p.iter().map(|x| x.text.as_str()).collect())
            .collect();
        assert_eq!(
            lines,
            [
                "Tom & Jo on trains. Tickets",
                "•  One",
                "•  https://b.test/x."
            ]
        );
        let links: Vec<_> = all
            .iter()
            .flatten()
            .filter_map(|p| p.link.as_deref())
            .collect();
        assert_eq!(links, ["https://a.test/?q=1&r=2", "https://b.test/x"]);
        assert!(all[0][1].bold && !all[0][2].bold);
        let items = "<ul><li><p>One</p></li><li></li><li>\n<p><b>Two</b></p></li></ul><p>End</p>";
        assert_eq!(plain(items), "•  One •  Two End");
    }

    #[test]
    fn plain_text_and_broken_html_are_kept_readable() {
        assert_eq!(paragraphs("Line one\n\nLine <3 two").len(), 2);
        assert_eq!(plain("<p>Cut off <a href="), "Cut off ");
        assert_eq!(plain("é <br/>ü <script>x"), "é  ü ");
        assert!(paragraphs("").is_empty());
    }
}
