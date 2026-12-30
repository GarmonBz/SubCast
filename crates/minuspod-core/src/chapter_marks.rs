//! Where the numbered tabs of the chapters and the times go below the sound of an episode.

/// The sizes that the player draws in, all in the same unit as the width.
#[derive(Debug, Clone, Copy)]
pub struct TabStyle {
    /// A tab is at least this wide.
    pub least: f32,
    /// One character on a tab.
    pub digit: f32,
    /// One character of a time.
    pub clock: f32,
    /// The times are in the same row, so they make way for the tabs.
    pub shared: bool,
}

/// A tab with one number, or with the first and last of chapters that are too close together.
#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub text: String,
    /// The numbers of those chapters, from 1.
    pub first: usize,
    pub last: usize,
    pub left: f32,
    pub width: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Time {
    pub text: String,
    pub center: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Marks {
    /// Where a chapter starts.
    pub lines: Vec<f32>,
    pub tabs: Vec<Tab>,
    pub times: Vec<Time>,
}

/// Between two tabs, and between a tab and a time.
const APART: f32 = 2.0;
const CLEAR: f32 = 4.0;
/// Between two times, at least.
const ROOM: f32 = 26.0;
/// Seconds from one time to the next.
const STEPS: [u32; 13] = [
    5, 10, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 18000, 36000,
];

struct Group {
    first: usize,
    last: usize,
    from: f32,
    to: f32,
}

impl Group {
    fn tab(&self, width: f32, style: &TabStyle) -> Tab {
        let text = if self.first == self.last {
            self.first.to_string()
        } else {
            format!("{}–{}", self.first, self.last)
        };
        let wide = (text.chars().count() as f32 * style.digit + 8.0).max(style.least);
        let left = f32::midpoint(self.from, self.to) - wide / 2.0;
        Tab {
            text,
            first: self.first,
            last: self.last,
            left: left.min(width - wide).max(0.0),
            width: wide,
        }
    }
}

fn clock(at: u32) -> String {
    let (h, m, s) = (at / 3600, at / 60 % 60, at % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// `starts` and `length` are in seconds.
pub fn chapter_marks(starts: &[f64], length: f64, width: f32, style: &TabStyle) -> Marks {
    if !(length > 1.0 && length.is_finite() && width > 0.0) {
        return Marks::default();
    }
    let x = |at: f64| (at / length).clamp(0.0, 1.0) as f32 * width;
    let inside = starts.iter().enumerate().filter(|(_, at)| **at < length);
    let mut groups: Vec<Group> = inside
        .map(|(i, at)| Group {
            first: i + 1,
            last: i + 1,
            from: x(*at),
            to: x(*at),
        })
        .collect();
    // One chapter from beginning to end says nothing.
    if groups.len() == 1 && groups[0].from < 1.0 {
        groups.clear();
    }
    let lines = groups.iter().map(|g| g.from).collect();
    let mut tabs: Vec<Tab> = Vec::new();
    let mut kept: Vec<Group> = Vec::new();
    for mut group in groups {
        let mut tab = group.tab(width, style);
        while let Some(before) = tabs.last()
            && tab.left < before.left + before.width + APART
        {
            tabs.pop();
            if let Some(before) = kept.pop() {
                group.first = before.first;
                group.from = before.from;
            }
            tab = group.tab(width, style);
        }
        kept.push(group);
        tabs.push(tab);
    }
    let longest = clock((length - 1.0) as u32).len() as f32 * style.clock;
    let fits = |step: &&u32| x(f64::from(**step)) >= longest + ROOM;
    let step = STEPS.iter().find(fits).copied();
    let all = step.map(|step| (0..).map(move |i| i * step));
    let all = all.into_iter().flatten();
    let times = all
        .take_while(|at| f64::from(*at) < length)
        .filter_map(|at| {
            let text = clock(at);
            let half = text.len() as f32 * style.clock / 2.0;
            let center = x(f64::from(at)).min(width - half).max(half);
            let taken = style.shared
                && tabs.iter().any(|t| {
                    center + half + CLEAR > t.left && center - half - CLEAR < t.left + t.width
                });
            (!taken).then_some(Time { text, center })
        })
        .collect();
    Marks { lines, tabs, times }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLE: TabStyle = TabStyle {
        least: 15.0,
        digit: 6.0,
        clock: 6.0,
        shared: true,
    };

    fn texts(marks: &Marks) -> (Vec<&str>, Vec<&str>) {
        let tabs = marks.tabs.iter().map(|t| t.text.as_str()).collect();
        (tabs, marks.times.iter().map(|t| t.text.as_str()).collect())
    }

    #[test]
    fn close_chapters_share_a_tab_and_times_make_way() {
        let starts = [0.0, 600.0, 630.0, 1500.0, 9999.0];
        let marks = chapter_marks(&starts, 3600.0, 720.0, &STYLE);
        // The one past the end is left out.
        assert_eq!(marks.lines, [0.0, 120.0, 126.0, 300.0]);
        let (tabs, times) = texts(&marks);
        assert_eq!(tabs, ["1", "2–3", "4"]);
        assert!(!times.contains(&"0:00") && !times.contains(&"10:00") && !times.contains(&"25:00"));
        assert!(times.contains(&"15:00"));
        // With a row of their own they are all there.
        let own = TabStyle {
            shared: false,
            ..STYLE
        };
        let marks = chapter_marks(&starts, 3600.0, 720.0, &own);
        assert_eq!(texts(&marks).1.len(), 12);
    }

    #[test]
    fn nothing_overlaps_or_sticks_out_however_many_there_are() {
        for (count, width) in [
            (1, 300.0),
            (7, 330.0),
            (25, 330.0),
            (80, 330.0),
            (120, 900.0),
        ] {
            for length in [40.0, 1000.0, 7300.0, 40_000.0] {
                let starts: Vec<f64> = (0..count)
                    .map(|i| f64::from(i) * length / f64::from(count))
                    .collect();
                let marks = chapter_marks(&starts, length, width, &STYLE);
                let tabs = &marks.tabs;
                assert!(tabs.windows(2).all(|w| w[0].left + w[0].width < w[1].left));
                assert!(
                    tabs.iter()
                        .all(|t| t.left >= 0.0 && t.left + t.width <= width)
                );
                assert!(
                    marks
                        .times
                        .windows(2)
                        .all(|w| w[1].center - w[0].center > 25.0)
                );
                assert_eq!(
                    marks.lines.len(),
                    if count == 1 { 0 } else { count as usize }
                );
                // They are not all in one.
                assert!(count == 1 || tabs.len() >= 4, "{count} {tabs:?}");
            }
        }
        assert_eq!(chapter_marks(&[0.0], 0.0, 300.0, &STYLE), Marks::default());
        assert_eq!(
            chapter_marks(&[0.0], f64::NAN, 300.0, &STYLE),
            Marks::default()
        );
    }
}
