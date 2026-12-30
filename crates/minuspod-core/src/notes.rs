//! Leaves the lists of chapters out of show notes. The apps show the chapters themselves, but
//! publishers write them into the notes, and the server adds its own list below that.

use crate::Details;

/// So many lines with a time make a list, or fewer below a heading that says so.
const LIST: usize = 3;
const LIST_WITH_HEADING: usize = 2;

impl Details {
    /// The description, without the chapters if they are known anyway.
    pub fn notes(&self) -> String {
        if self.chapters.is_empty() {
            return self.description.clone();
        }
        without_chapters(&self.description)
    }
}

/// A piece of the source.
#[derive(Clone, Copy)]
enum Part<'a> {
    Text(&'a str),
    /// With its brackets.
    Tag(&'a str),
    /// A line break in plain text.
    Break,
}

/// Its name in small letters, and whether it closes.
fn name(tag: &str) -> (String, bool) {
    let inside = tag.trim_start_matches('<');
    let closing = inside.starts_with('/');
    let inside = inside.trim_start_matches('/');
    let end = inside.find(|c: char| !c.is_ascii_alphanumeric());
    let name = &inside[..end.unwrap_or(inside.len())];
    (name.to_ascii_lowercase(), closing)
}

fn ends_line(tag: &str) -> bool {
    let blocks = [
        "br",
        "p",
        "div",
        "ul",
        "ol",
        "li",
        "tr",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "hr",
        "blockquote",
    ];
    blocks.contains(&name(tag).0.as_str())
}

fn parts(source: &str) -> Vec<Part<'_>> {
    let is_html = ["</", "/>", "<br", "<p>"]
        .iter()
        .any(|t| source.contains(t));
    let mut all = Vec::new();
    if !is_html {
        for line in source.split_inclusive('\n') {
            let text = line.trim_end_matches('\n');
            all.push(Part::Text(text));
            if text.len() < line.len() {
                all.push(Part::Break);
            }
        }
        return all;
    }
    let mut rest = source;
    while !rest.is_empty() {
        let (text, tail) = rest.split_at(rest.find('<').unwrap_or(rest.len()));
        if !text.is_empty() {
            all.push(Part::Text(text));
        }
        let end = tail.find('>').map_or(tail.len(), |e| e + 1);
        if !tail.is_empty() {
            all.push(Part::Tag(&tail[..end]));
        }
        rest = &tail[end..];
    }
    all
}

/// What is between two line breaks.
struct Line {
    /// Which parts it has. The break after it is not among them.
    from: usize,
    to: usize,
    text: String,
    /// It leads somewhere else than to a time in the episode.
    leads_away: bool,
}

fn lines(parts: &[Part]) -> Vec<Line> {
    let mut all = Vec::new();
    let mut from = 0;
    for i in 0..=parts.len() {
        let ends = match parts.get(i) {
            Some(Part::Tag(t)) => ends_line(t),
            Some(Part::Text(_)) => false,
            Some(Part::Break) | None => true,
        };
        if !ends {
            continue;
        }
        let mut text = String::new();
        let mut leads_away = false;
        let mut link: Option<(&str, usize)> = None;
        for part in &parts[from..i] {
            match part {
                Part::Text(t) => text.push_str(t),
                Part::Tag(t) => match (name(t), link) {
                    ((n, false), _) if n == "a" => link = Some((t, text.len())),
                    ((n, true), Some((tag, start))) if n == "a" => {
                        let is_time = time(text[start..].trim()).is_some_and(|t| t.1.is_empty());
                        let in_time = ["t=", "#", "start="].iter().any(|x| tag.contains(x));
                        leads_away |= !is_time && !in_time;
                        link = None;
                    }
                    _ => {}
                },
                Part::Break => {}
            }
        }
        let text = text.replace("&nbsp;", " ").replace("&#160;", " ");
        leads_away |= text.contains("://");
        let text = text.trim().to_owned();
        all.push(Line {
            from,
            to: i,
            text,
            leads_away,
        });
        from = i + 1;
    }
    all
}

/// The time at the beginning in seconds, and what follows it.
fn time(text: &str) -> Option<(u32, &str)> {
    let end = text.find(|c: char| !c.is_ascii_digit() && c != ':');
    let (clock, rest) = text.split_at(end.unwrap_or(text.len()));
    let clock = clock.strip_suffix(':').unwrap_or(clock);
    let units: Vec<&str> = clock.split(':').collect();
    let whole = (2..=3).contains(&units.len())
        && (1..=3).contains(&units[0].len())
        && units[1..].iter().all(|u| u.len() == 2);
    if !whole {
        return None;
    }
    let mut seconds = 0;
    for unit in units {
        seconds = seconds * 60 + unit.parse::<u32>().ok()?;
    }
    Some((seconds, rest))
}

/// When the chapter in a line begins. The time is before its name or after it.
fn chapter(line: &Line) -> Option<u32> {
    let open = |c: char| c.is_whitespace() || "([•·*-–—".contains(c);
    let text = line.text.trim_start_matches(open);
    let named = |s: &str| s.chars().any(char::is_alphabetic);
    if line.leads_away {
        return None;
    }
    if let Some((at, rest)) = time(text) {
        let next = rest.trim_start().to_ascii_lowercase();
        let of_day = ["am", "pm", "a.m", "p.m"].iter().any(|x| {
            next.strip_prefix(x)
                .is_some_and(|r| !r.starts_with(char::is_alphabetic))
        });
        return (named(rest) && !of_day).then_some(at);
    }
    let text = text.trim_end_matches([')', ']', ' ']);
    let start = text.rfind(|c: char| !c.is_ascii_digit() && c != ':')?;
    let start = start + text[start..].chars().next()?.len_utf8();
    let (before, clock) = text.split_at(start);
    let apart =
        before.ends_with(['(', '[', '-', '–', '—']) || before.trim_end().ends_with(['-', '–', '—']);
    let (at, _) = time(clock)?;
    (apart && named(before)).then_some(at)
}

fn is_heading(text: &str) -> bool {
    let letters = |c: &char| c.is_alphabetic() || *c == ' ';
    let words: String = text.chars().filter(letters).collect();
    let known = [
        "chapters",
        "chapter list",
        "chapter markers",
        "episode chapters",
        "timestamps",
        "time stamps",
        "timecodes",
    ];
    known.contains(&words.trim().to_lowercase().as_str())
}

fn without_chapters(source: &str) -> String {
    let parts = parts(source);
    let lines = lines(&parts);
    let filled: Vec<&Line> = lines.iter().filter(|l| !l.text.is_empty()).collect();
    let mut gone = vec![false; parts.len()];
    let mut i = 0;
    while i < filled.len() {
        let mut end = i;
        let mut last = 0;
        while let Some(at) = filled.get(end).and_then(|l| chapter(l))
            && at >= last
        {
            (last, end) = (at, end + 1);
        }
        let heading = i > 0 && is_heading(&filled[i - 1].text);
        if end - i < if heading { LIST_WITH_HEADING } else { LIST } {
            i = end.max(i + 1);
            continue;
        }
        for line in &filled[i - usize::from(heading)..end] {
            for at in line.from..line.to {
                gone[at] |= matches!(parts[at], Part::Text(_));
            }
            // The break after it. Other tags have a partner, and go if nothing is left in between.
            match parts.get(line.to) {
                Some(Part::Break) => gone[line.to] = true,
                Some(Part::Tag(t)) if name(t).0 == "br" => gone[line.to] = true,
                _ => {}
            }
        }
        i = end;
    }
    if !gone.contains(&true) {
        return source.to_owned();
    }
    let mut left: Vec<Part> = Vec::new();
    for (part, gone) in parts.iter().zip(gone) {
        if gone {
            continue;
        }
        if let Part::Tag(t) = part
            && let (closes, true) = name(t)
        {
            let filled = |p: &Part| !matches!(p, Part::Text(t) if t.trim().is_empty());
            if let Some(at) = left.iter().rposition(filled)
                && matches!(left[at], Part::Tag(t) if name(t) == (closes, false))
            {
                left.truncate(at);
                continue;
            }
        }
        left.push(*part);
    }
    let words = left.iter().map(|p| match p {
        Part::Text(t) | Part::Tag(t) => *t,
        Part::Break => "\n",
    });
    words.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_of_chapters_are_left_out_of_html() {
        // As a publisher writes it, and what the server adds.
        let notes = "<p>The best of the year.</p><p><strong>Chapters</strong></p>\
            <ul><li><p>00:00 The awards</p></li>\n<li><p>01:28 Best Drama</p></li><li><p>1:04:01 Q&amp;A</p></li></ul>\
            <p><strong>Nominees</strong></p><ul><li><p><b>Drama</b> — One, Two</p></li></ul>\
            <p>Chapters</p><p>00:01 The awards<br>01:32 Best Drama<br>03:51 Q&amp;A</p>\
            <p><a href=\"https://a.test\">Review</a></p>";
        assert_eq!(
            without_chapters(notes),
            "<p>The best of the year.</p><p><strong>Nominees</strong></p>\
             <ul><li><p><b>Drama</b> — One, Two</p></li></ul><p><a href=\"https://a.test\">Review</a></p>"
        );
        let linked = "<p>Hi</p><a href='https://y.test/?t=0'>0:00</a> One<br/>\
            <a href='https://y.test/?t=9'>0:09</a> Two<br/><a href='https://y.test/?t=70'>1:10</a> Three<br/>Bye";
        assert_eq!(without_chapters(linked), "<p>Hi</p>Bye");
    }

    #[test]
    fn lists_of_chapters_are_left_out_of_plain_text() {
        let notes = "About trains.\n\nTimestamps:\n(0:00) Intro\n(2:10) Yard\n\nThanks!";
        assert_eq!(without_chapters(notes), "About trains.\n\n\nThanks!");
        let after = "Hello\n• Intro (0:00)\n• The yard - 2:10\n• End [10:00]";
        assert_eq!(without_chapters(after), "Hello\n");
    }

    #[test]
    fn other_lines_with_times_stay() {
        for notes in [
            // Too few, links to more, times of the day, and out of order.
            "Listen from 12:30 on.\n12:30 The yard\n14:00 The hump",
            "0:10 Map https://a.test\n0:20 Photos https://b.test\n0:30 Book https://c.test",
            "<p>0:10 <a href='https://a.test'>Map</a><br>0:20 <a href='https://b.test'>Book</a><br>0:30 <a href='https://c.test'>Site</a></p>",
            "7:30 PM Doors\n8:00 PM Show\n9:30 pm Party",
            "3:16 John\n1:01 Genesis\n2:02 Exodus",
            "Chapters\nOne\nTwo",
            "<p>Cut off <a href=",
            "",
        ] {
            assert_eq!(without_chapters(notes), notes);
        }
    }

    #[test]
    fn notes_keep_the_list_if_there_are_no_chapters_to_show() {
        let mut d = Details {
            description: "0:00 A\n1:00 B\n2:00 C".into(),
            ..Default::default()
        };
        assert_eq!(d.notes(), d.description);
        d.chapters = vec![Default::default()];
        assert_eq!(d.notes(), "");
    }
}
