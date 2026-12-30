//! The seek bar. It shows how the episode sounds, with a line where each chapter starts that ends
//! in a tab with its number, and the times between those tabs. The name of a chapter shows while the
//! mouse is on it. Each bookmark has a dot. While nothing is known about the sound it is a plain bar.

use iced::{
    Border, Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Renderer, Size, Theme,
    advanced::{
        Clipboard, Layout, Renderer as _, Shell, Widget,
        image::{Handle, Image, Renderer as _},
        layout, mouse, renderer,
        text::{self, Paragraph as _, Renderer as _},
        widget::{Tree, tree},
    },
    alignment,
};

use minuspod_core::{Marks as ChapterMarks, Spectrum, TabStyle, chapter_marks, close_times};

use crate::{
    format,
    marking::MarkEvent,
    theme::{BOLD, CUT, FONT, LINE, Paint, RAISED, TEXT, TEXT2, look},
};

const HEIGHT: f32 = 50.0;
/// The sound itself. The lines of the chapters stand out a little above it.
const WAVE: f32 = 33.0;
const ABOVE: f32 = 2.0;
/// The row of the tabs and the times.
const TAB: f32 = HEIGHT - WAVE - ABOVE;
const STYLE: TabStyle = TabStyle {
    least: 15.0,
    digit: 6.0,
    clock: 6.0,
    shared: true,
};
const RAIL: f32 = 5.0;
/// Between two chapters.
const GAP: f32 = 4.0;
const HANDLE: f32 = 7.0;

/// A close-up is higher. Below its times it narrows down to the place that it shows.
const CLOSE: f32 = 64.0;
const TIMES: f32 = 15.0;
const FUNNEL: f32 = 14.0;
pub const CLOSE_HEIGHT: f32 = ABOVE + CLOSE + TIMES + FUNNEL;
/// Between two times below it.
const APART: f64 = 80.0;

/// How near the mouse has to be to the end of a mark to take hold of it.
const GRIP: f32 = 8.0;
/// So many pixels away a sentence still holds the end of a mark.
const HOLD: f32 = 6.0;

/// The missed ads that are being marked. All times are from start to end.
pub struct Marks<'a, Message> {
    pub marks: Vec<(f64, f64)>,
    pub chosen: Option<usize>,
    /// What may be an ad, each with its number.
    pub offers: Vec<(usize, f64, f64)>,
    pub on: Box<dyn Fn(MarkEvent) -> Message + 'a>,
}

pub struct Timeline<'a, Message> {
    at: f64,
    length: f64,
    /// Where each chapter starts, and its name.
    chapters: Vec<(f64, &'a str)>,
    /// The picture of each chapter that has one.
    pictures: Vec<Option<Handle>>,
    /// The numbers of the chapters that do not play, from 0.
    skipped: Vec<usize>,
    bookmarks: Vec<f64>,
    /// How far a preview can be played. None if all of it is there.
    ready: Option<f64>,
    marks: Option<Marks<'a, Message>>,
    /// The part that is shown closely.
    view: Option<(f64, f64)>,
    /// If this is the close-up. Otherwise it is the whole episode.
    close: bool,
    /// The sound as heard and as not heard.
    sound: Option<[Handle; 2]>,
    /// If the sound is shown by its tones. Then nothing may lie on it and change its colours.
    toned: bool,
    paint: Paint,
    /// What the bar lies on.
    ground: Color,
    on_drag: Box<dyn Fn(f64) -> Message + 'a>,
    on_drop: Message,
}

pub fn timeline<'a, Message>(
    (at, length): (f64, f64),
    chapters: Vec<(f64, &'a str)>,
    bookmarks: Vec<f64>,
    sound: Option<[Handle; 2]>,
    (paint, ground): (Paint, Color),
    on_drag: impl Fn(f64) -> Message + 'a,
    on_drop: Message,
) -> Timeline<'a, Message> {
    Timeline {
        at,
        length: length.max(1.0),
        chapters,
        pictures: Vec::new(),
        skipped: Vec::new(),
        bookmarks,
        ready: None,
        marks: None,
        view: None,
        close: false,
        toned: false,
        sound,
        paint,
        ground,
        on_drag: Box::new(on_drag),
        on_drop,
    }
}

#[derive(Default)]
struct State {
    dragging: bool,
    /// The mark whose start or end is being moved.
    held: Option<(usize, bool)>,
    hovered: bool,
}

impl<'a, Message> Timeline<'a, Message> {
    pub fn marks(mut self, marks: Marks<'a, Message>) -> Self {
        self.marks = Some(marks);
        self
    }

    pub fn toned(mut self, toned: bool) -> Self {
        self.toned = toned;
        self
    }

    /// Frames the part that a close-up shows. The marks are moved there.
    pub fn framed(mut self, view: Option<(f64, f64)>) -> Self {
        self.view = view;
        self
    }

    /// Only shows this part, and larger.
    pub fn close(mut self, view: (f64, f64)) -> Self {
        (self.view, self.close) = (Some(view), true);
        self
    }

    /// From when to when this shows the episode.
    fn span(&self) -> (f64, f64) {
        let view = self.view.filter(|v| self.close && v.1 > v.0);
        view.unwrap_or((0.0, self.length))
    }

    /// The height of the sound, and of everything.
    fn heights(&self) -> (f32, f32) {
        if self.close {
            (CLOSE, CLOSE_HEIGHT)
        } else {
            (WAVE, HEIGHT)
        }
    }

    fn shows(&self, at: f64) -> bool {
        let (from, to) = self.span();
        at >= from && at <= to
    }

    /// One for each chapter.
    pub fn pictures(mut self, pictures: Vec<Option<Handle>>) -> Self {
        self.pictures = pictures;
        self
    }

    pub fn skipped(mut self, chapters: Vec<usize>) -> Self {
        self.skipped = chapters;
        self
    }

    /// From when to when nothing plays.
    fn gaps(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.skipped.iter().filter_map(|i| {
            let from = self.chapters.get(*i)?.0;
            let to = self.chapters.get(i + 1).map_or(self.length, |c| c.0);
            Some((from, to.min(self.length)))
        })
    }

    /// The rest is still being made.
    pub fn ready(mut self, until: Option<f64>) -> Self {
        self.ready = until.filter(|u| *u < self.length);
        self
    }

    fn x_of(&self, time: f64, bounds: Rectangle) -> f32 {
        let (from, to) = self.span();
        let part = (time - from) / (to - from);
        bounds.x + part.clamp(0.0, 1.0) as f32 * bounds.width
    }

    /// The end of a mark at this place. The chosen one goes first if two are close.
    fn grip(&self, x: f32, bounds: Rectangle) -> Option<(usize, bool)> {
        let m = self.marks.as_ref()?;
        if self.view.is_some() && !self.close {
            return None;
        }
        let ends = m.marks.iter().enumerate().flat_map(|(i, (from, to))| {
            [(i, true, *from), (i, false, *to)].map(|(i, start, at)| {
                let far = (self.x_of(at, bounds) - x).abs();
                (i, start, far)
            })
        });
        let shown = |i: usize, start: bool| {
            let (from, to) = m.marks[i];
            self.shows(if start { from } else { to })
        };
        let near = ends.filter(|e| e.2 <= GRIP && shown(e.0, e.1));
        let first = |e: &(usize, bool, f32)| (m.chosen != Some(e.0), e.2);
        near.min_by(|a, b| first(a).0.cmp(&first(b).0).then(a.2.total_cmp(&b.2)))
            .map(|e| (e.0, e.1))
    }

    /// The mark or the outline at this place, and what a click on it does.
    fn stretch(&self, x: f32, bounds: Rectangle) -> Option<MarkEvent> {
        let m = self.marks.as_ref()?;
        // One in a long episode is only some pixels wide.
        let (first, last) = self.span();
        let over = |from: f64, to: f64| {
            to > first
                && from < last
                && x >= self.x_of(from, bounds) - 2.0
                && x <= self.x_of(to, bounds) + 2.0
        };
        let mark = m.marks.iter().position(|(from, to)| over(*from, *to));
        let offer = m.offers.iter().find(|(_, from, to)| over(*from, *to));
        mark.filter(|i| m.chosen != Some(*i))
            .map(MarkEvent::Choose)
            .or(offer.map(|o| MarkEvent::Take(o.0)))
    }

    fn time_at(&self, x: f32, bounds: Rectangle) -> f64 {
        let part = ((x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
        let (from, to) = self.span();
        from + f64::from(part) * (to - from)
    }

    /// Where each strip starts and ends, in seconds.
    fn strips(&self) -> Vec<(f64, f64)> {
        let inside = self.chapters.iter().map(|c| c.0);
        // One that starts within the first seconds would only be a sliver.
        let inside = inside.filter(|at| *at > self.length * 0.002 && *at < self.length);
        let mut edges = vec![0.0];
        edges.extend(inside);
        edges.push(self.length);
        edges.windows(2).map(|w| (w[0], w[1])).collect()
    }
}

fn quad(renderer: &mut Renderer, bounds: Rectangle, radius: f32, border: f32, color: Color) {
    let quad = renderer::Quad {
        bounds,
        border: Border::default()
            .rounded(radius)
            .width(border)
            .color(look(LINE)),
        ..Default::default()
    };
    renderer.fill_quad(quad, color);
}

/// How big a picture is shown above the mouse.
fn fitting(picture: &Handle) -> Size {
    const MOST: f32 = 150.0;
    let Handle::Rgba { width, height, .. } = picture else {
        return Size::new(MOST, MOST);
    };
    let (width, height) = (*width as f32, *height as f32);
    let part = MOST / width.max(height).max(1.0);
    Size::new(width * part, height * part)
}

/// In the middle of `place`.
fn write(r: &mut Renderer, content: &str, size: f32, font: Font, place: Rectangle, color: Color) {
    let text = text::Text {
        content: content.to_owned(),
        bounds: Size::new(place.width + 8.0, place.height),
        size: Pixels(size),
        line_height: text::LineHeight::default(),
        font,
        align_x: text::Alignment::Center,
        align_y: alignment::Vertical::Center,
        shaping: text::Shaping::Basic,
        wrapping: text::Wrapping::None,
    };
    r.fill_text(text, place.center(), color, place.expand(4.0));
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for Timeline<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.heights().1))
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, self.heights().1)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(at) = cursor.position_over(bounds) {
                    state.held = self.grip(at.x, bounds);
                    if state.held.is_some() {
                        shell.capture_event();
                        return;
                    }
                    if let Some(m) = &self.marks
                        && let Some(event) = self.stretch(at.x, bounds)
                    {
                        shell.publish((m.on)(event));
                        shell.capture_event();
                        return;
                    }
                    state.dragging = true;
                    shell.publish((self.on_drag)(self.time_at(at.x, bounds)));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.held.is_some() =>
            {
                if let (Some((i, start)), Some(m)) = (state.held.take(), &self.marks) {
                    let reach = f64::from(HOLD / bounds.width.max(1.0));
                    let (from, to) = self.span();
                    let reach = reach * (to - from);
                    shell.publish((m.on)(MarkEvent::Drop(i, start, reach)));
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.dragging => {
                state.dragging = false;
                shell.publish(self.on_drop.clone());
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                if let (Some((i, start)), Some(m), Some(at)) =
                    (state.held, &self.marks, cursor.land().position())
                {
                    let to = self.time_at(at.x, bounds);
                    shell.publish((m.on)(MarkEvent::Drag(i, start, to)));
                }
                if state.dragging
                    && let Some(at) = cursor.land().position()
                {
                    shell.publish((self.on_drag)(self.time_at(at.x, bounds)));
                }
                let hovered = cursor.is_over(bounds);
                if hovered || state.hovered {
                    // The name under the mouse changes along the way.
                    shell.request_redraw();
                }
                state.hovered = hovered;
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        let State { dragging, held, .. } = tree.state.downcast_ref::<State>();
        let over = cursor.position_over(layout.bounds());
        if held.is_some() || over.is_some_and(|at| self.grip(at.x, layout.bounds()).is_some()) {
            return mouse::Interaction::ResizingHorizontally;
        }
        if *dragging || cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let State { dragging, held, .. } = tree.state.downcast_ref::<State>();
        let mouse = if *dragging || held.is_some() {
            cursor.land().position()
        } else {
            cursor.position_over(bounds)
        };
        let mouse = mouse.map(|at| self.time_at(at.x, bounds));
        let x = |time: f64| self.x_of(time, bounds);
        let wave = self.heights().0;
        // The middle of the sound.
        let middle = bounds.y + ABOVE + wave / 2.0;
        let heard = x(self.at);
        let area = |from: f32, to: f32, height: f32| Rectangle {
            x: from,
            y: middle - height / 2.0,
            width: (to - from).max(0.0),
            height,
        };
        let (start, end) = (bounds.x, bounds.x + bounds.width);
        let strips = self.strips();
        let gaps: Vec<_> = self.gaps().map(|(from, to)| (x(from), x(to))).collect();
        let under = strips
            .iter()
            .filter(|_| !self.close)
            .find(|(from, to)| mouse.is_some_and(|m| m >= *from && m < *to));
        if let Some((from, to)) = under {
            let light = look(TEXT).scale_alpha(0.08);
            quad(renderer, area(x(*from), x(*to), WAVE), 3.0, 0.0, light);
        }
        if let Some([done, rest]) = &self.sound {
            let whole = area(start, end, wave);
            let mut part = |handle: &Handle, clip| {
                renderer.draw_image(Image::new(handle.clone()), whole, clip);
            };
            let there = self.ready.map_or(end, x);
            let mut from = start;
            for (gap, to) in gaps.iter().copied().chain([(there, there)]) {
                part(done, area(from, gap.min(heard).min(there), wave));
                part(rest, area(from.max(heard), gap.min(there), wave));
                from = to;
            }
            for (from, to) in &gaps {
                let mut faint = |handle: &Handle, clip| {
                    let picture = Image::new(handle.clone()).opacity(0.45_f32);
                    renderer.draw_image(picture, whole, clip);
                };
                // A waveform is grey there anyway, and a spectrum only where it was heard.
                let turn = if self.toned {
                    heard.clamp(*from, *to)
                } else {
                    *from
                };
                faint(done, area(*from, turn, wave));
                faint(rest, area(turn, *to, wave));
            }
        } else if self.ready.is_none() {
            quad(
                renderer,
                area(start, end, RAIL),
                RAIL / 2.0,
                0.0,
                self.paint.rest,
            );
            let done = area(start, heard, RAIL);
            quad(renderer, done, RAIL / 2.0, 0.0, self.paint.fill);
            for (from, to) in &gaps {
                quad(renderer, area(*from, *to, RAIL), 0.0, 0.0, look(LINE));
            }
        }
        // A layer of its own, or it would lie under the picture.
        renderer.with_layer(*viewport, |renderer| {
            if let Some(ready) = self.ready {
                self.draw_rest(renderer, bounds, x(ready), ready);
            }
            if let Some(m) = &self.marks {
                self.draw_ads(renderer, bounds, m);
            }
            if self.close {
                self.draw_times(renderer, bounds);
                if self.toned {
                    self.draw_scale(renderer, bounds);
                }
            } else {
                self.draw_marks(renderer, bounds);
                self.draw_frame(renderer, bounds);
            }
            for at in self.bookmarks.iter().filter(|at| self.shows(**at)) {
                let at = Point::new(x(*at) - 3.0, bounds.y);
                quad(
                    renderer,
                    Rectangle::new(at, Size::new(6.0, 6.0)),
                    3.0,
                    0.0,
                    look(CUT),
                );
            }
            if !self.shows(self.at) {
                return;
            }
            if self.sound.is_some() || self.close {
                let wide = if mouse.is_some() { 3.0 } else { 2.0 };
                let line = area(heard - wide / 2.0, heard + wide / 2.0, wave + 2.0);
                quad(renderer, line, 1.0, 0.0, look(TEXT));
            } else {
                let radius = HANDLE + if mouse.is_some() { 1.5 } else { 0.0 };
                let handle = area(heard - radius, heard + radius, radius * 2.0);
                quad(renderer, handle, radius, 0.0, self.paint.fill);
            }
        });
        if let Some(time) = mouse {
            self.draw_label(renderer, time, x(time), bounds, viewport);
        }
    }
}

impl<Message> Timeline<'_, Message> {
    /// Dots for what is not there yet, and up to where it is.
    fn draw_rest(&self, renderer: &mut Renderer, bounds: Rectangle, from: f32, ready: f64) {
        const STEP: f32 = 7.0;
        let end = bounds.x + bounds.width;
        let middle = bounds.y + ABOVE + WAVE / 2.0;
        let dots = ((end - from) / STEP).max(0.0) as usize;
        for i in 1..dots {
            // Counted from the end, so that they stand still.
            let at = Point::new(end - i as f32 * STEP, middle - 1.0);
            let dot = Rectangle::new(at, Size::new(2.0, 2.0));
            quad(renderer, dot, 1.0, 0.0, self.paint.rest);
        }
        if ready <= 0.0 {
            return;
        }
        let line = Rectangle {
            x: from - 0.75,
            y: bounds.y,
            width: 1.5,
            height: ABOVE + WAVE,
        };
        quad(renderer, line, 0.0, 0.0, self.paint.mark);
        let wide = 100.0_f32.min(bounds.width);
        let place = Rectangle {
            x: (from - wide / 2.0).clamp(bounds.x, end - wide),
            y: bounds.y + HEIGHT - TAB,
            width: wide,
            height: TAB,
        };
        let text = format!("ready to {}", format::duration(ready));
        write(renderer, &text, 11.0, FONT, place, look(TEXT));
    }

    /// The times below a close-up, and lines of light down to its place in the whole episode.
    fn draw_times(&self, renderer: &mut Renderer, bounds: Rectangle) {
        let row = bounds.y + ABOVE + CLOSE;
        let (from, to) = self.span();
        let apart = APART * (to - from) / f64::from(bounds.width.max(1.0));
        for at in close_times((from, to), apart) {
            let x = self.x_of(at, bounds);
            if x < bounds.x + 20.0 || x > bounds.x + bounds.width - 20.0 {
                continue;
            }
            let place = Rectangle::new(Point::new(x - 30.0, row), Size::new(60.0, TIMES));
            let time = format::duration(at);
            write(renderer, &time, 11.0, FONT, place, look(TEXT2));
        }
        let (left, right) = self.framing((from, to), bounds);
        // Narrow columns, as steps would show in lines that are nearly flat.
        const COLUMN: f32 = 2.0;
        let light = look(TEXT).scale_alpha(0.12);
        let end = bounds.x + bounds.width;
        let mut x = bounds.x;
        while x < end {
            let middle = x + COLUMN / 2.0;
            let part = if middle < left {
                (middle - bounds.x) / (left - bounds.x)
            } else if middle > right {
                (end - middle) / (end - right)
            } else {
                1.0
            };
            let column = renderer::Quad {
                bounds: Rectangle {
                    x,
                    y: row + TIMES,
                    width: COLUMN,
                    height: FUNNEL * part,
                },
                snap: false,
                ..Default::default()
            };
            renderer.fill_quad(column, light);
            x += COLUMN;
        }
    }

    /// How high the tones at the top and at the bottom are.
    fn draw_scale(&self, renderer: &mut Renderer, bounds: Rectangle) {
        const WIDE: f32 = 34.0;
        const HIGH: f32 = 13.0;
        let [high, low] = Spectrum::ENDS;
        let top = bounds.y + ABOVE;
        for (text, y) in [(high, top), (low, top + CLOSE - HIGH)] {
            let at = Point::new(bounds.x + bounds.width - WIDE, y);
            let place = Rectangle::new(at, Size::new(WIDE, HIGH));
            quad(renderer, place, 2.0, 0.0, Color::BLACK.scale_alpha(0.55));
            write(renderer, text, 9.0, FONT, place, Color::WHITE);
        }
    }

    /// Where a part lies in the whole episode.
    fn framing(&self, (from, to): (f64, f64), bounds: Rectangle) -> (f32, f32) {
        const LEAST: f32 = 10.0;
        let x = |t: f64| bounds.x + (t / self.length).clamp(0.0, 1.0) as f32 * bounds.width;
        let (left, right) = (x(from) - 1.0, x(to) + 1.0);
        let more = ((LEAST - (right - left)) / 2.0).max(0.0);
        // All of it stays in the picture, also at the beginning and at the end.
        let end = bounds.x + bounds.width;
        let left = (left - more).clamp(bounds.x - 1.0, end - LEAST);
        (left, (right + more).clamp(left + LEAST, end + 1.0))
    }

    fn draw_frame(&self, renderer: &mut Renderer, bounds: Rectangle) {
        let Some(view) = self.view else { return };
        let (left, right) = self.framing(view, bounds);
        let frame = renderer::Quad {
            bounds: Rectangle {
                x: left,
                y: bounds.y,
                width: right - left,
                height: ABOVE + WAVE + 1.0,
            },
            border: Border::default().rounded(3.0).width(1.5).color(look(TEXT)),
            ..Default::default()
        };
        renderer.fill_quad(frame, Color::TRANSPARENT);
    }

    fn chapter_marks(&self, width: f32) -> ChapterMarks {
        let starts: Vec<f64> = self.chapters.iter().map(|c| c.0).collect();
        // Without a length there are no times either.
        let length = if self.length > 1.0 { self.length } else { 0.0 };
        chapter_marks(&starts, length, width, &STYLE)
    }

    /// Marked ads are filled and have a handle at each end. What only may be one has a broken line.
    fn draw_ads(&self, renderer: &mut Renderer, bounds: Rectangle, m: &Marks<'_, Message>) {
        let color = look(CUT);
        let (first, last) = self.span();
        let seen = |from: f64, to: f64| to > first && from < last;
        let wave = self.heights().0;
        // They are moved in the close-up if there is one.
        let handles = self.close || self.view.is_none();
        let place = |from: f64, to: f64| {
            let (from, to) = (self.x_of(from, bounds), self.x_of(to, bounds));
            Rectangle {
                x: from,
                y: bounds.y + 1.0,
                width: (to - from).max(3.0),
                height: wave + ABOVE,
            }
        };
        let mut fill = |x, y, width, height, radius, color| {
            let part = Rectangle {
                x,
                y,
                width,
                height,
            };
            quad(renderer, part, radius, 0.0, color);
        };
        for (_, from, to) in m.offers.iter().filter(|o| seen(o.1, o.2)) {
            let r = place(*from, *to);
            if !self.toned {
                fill(r.x, r.y, r.width, r.height, 0.0, color.scale_alpha(0.12));
            }
            let (mut x, mut y) = (0.0, 0.0);
            while x < r.width {
                let wide = 4.0_f32.min(r.width - x);
                fill(r.x + x, r.y, wide, 1.5, 0.0, color);
                fill(r.x + x, r.y + r.height - 1.5, wide, 1.5, 0.0, color);
                x += 7.0;
            }
            while y < r.height {
                let high = 4.0_f32.min(r.height - y);
                fill(r.x, r.y + y, 1.5, high, 0.0, color);
                fill(r.x + r.width - 1.5, r.y + y, 1.5, high, 0.0, color);
                y += 7.0;
            }
        }
        for (i, (from, to)) in m.marks.iter().enumerate() {
            if !seen(*from, *to) {
                continue;
            }
            let r = place(*from, *to);
            let chosen = m.chosen == Some(i);
            let alpha = match (self.close, chosen) {
                // Its sound is what is looked at.
                (true, _) => 0.2,
                (_, true) => 0.5,
                _ => 0.3,
            };
            if self.toned {
                fill(r.x, r.y, r.width, 2.0, 0.0, color);
                fill(r.x, r.y + r.height - 2.0, r.width, 2.0, 0.0, color);
                fill(r.x, r.y, 2.0, r.height, 0.0, color);
                fill(r.x + r.width - 2.0, r.y, 2.0, r.height, 0.0, color);
            } else {
                fill(r.x, r.y, r.width, r.height, 0.0, color.scale_alpha(alpha));
            }
            for (x, side, at) in [(r.x, -1.0, *from), (r.x + r.width, 1.0, *to)] {
                if !handles || !self.shows(at) {
                    continue;
                }
                fill(x - 0.75, r.y, 1.5, r.height, 0.0, color);
                // Outside of the mark, so that both ends of a short one can be taken.
                let left = if side < 0.0 { x - 5.0 } else { x };
                let ink = if chosen { look(TEXT) } else { color };
                let high = (r.height - 16.0).min(30.0);
                fill(left, r.y + (r.height - high) / 2.0, 5.0, high, 2.5, ink);
            }
        }
    }

    /// The lines of the chapters, their tabs, and the times.
    fn draw_marks(&self, renderer: &mut Renderer, bounds: Rectangle) {
        let marks = self.chapter_marks(bounds.width);
        let row = bounds.y + HEIGHT - TAB;
        let Paint { mark, on_mark, .. } = self.paint;
        // Without a sound to cross, a line only comes down from the bar.
        let top = if self.sound.is_some() {
            bounds.y
        } else {
            row - WAVE / 2.0 - 8.0
        };
        let line = |x: f32, wide: f32| Rectangle {
            x: (bounds.x + x - wide / 2.0).max(bounds.x),
            y: top,
            width: wide,
            height: row - top,
        };
        for x in &marks.lines {
            quad(renderer, line(*x, GAP), 0.0, 0.0, self.ground);
        }
        for x in &marks.lines {
            quad(renderer, line(*x, 1.5), 0.0, 0.0, mark);
        }
        for tab in &marks.tabs {
            let place = Rectangle {
                x: bounds.x + tab.left,
                y: row,
                width: tab.width,
                height: TAB,
            };
            let silent = (tab.first..=tab.last).all(|n| self.skipped.contains(&(n - 1)));
            let (mark, on_mark) = if silent {
                (look(LINE), look(TEXT2))
            } else {
                (mark, on_mark)
            };
            quad(renderer, place, 2.0, 0.0, mark);
            // The notch below, in steps too small to see.
            for step in 0..6_u8 {
                let up = f32::from(step) * 0.5;
                let open = tab.width * (1.0 - (up + 0.25) / 3.0);
                let cut = Rectangle {
                    x: place.center_x() - open / 2.0,
                    y: place.y + TAB - up - 0.5,
                    width: open,
                    height: 0.5,
                };
                quad(renderer, cut, 0.0, 0.0, self.ground);
            }
            let upper = Rectangle {
                height: TAB - 2.0,
                ..place
            };
            write(renderer, &tab.text, 10.0, BOLD, upper, on_mark);
        }
        // Those would lie under the words about what is ready.
        for time in marks.times.iter().filter(|_| self.ready.is_none()) {
            let place = Rectangle {
                x: bounds.x + time.center - 30.0,
                y: row,
                width: 60.0,
                height: TAB,
            };
            write(renderer, &time.text, 11.0, FONT, place, look(TEXT2));
        }
    }

    /// The chapter's picture and name and the time, above the mouse.
    fn draw_label(
        &self,
        renderer: &mut Renderer,
        time: f64,
        x: f32,
        bounds: Rectangle,
        viewport: &Rectangle,
    ) {
        type Paragraph = <Renderer as text::Renderer>::Paragraph;
        let plain = |content: String, font| text::Text {
            content,
            bounds: Size::new(420.0, 20.0),
            size: Pixels(13.0),
            line_height: text::LineHeight::default(),
            font,
            align_x: text::Alignment::Left,
            align_y: alignment::Vertical::Center,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        };
        let chapter = self.chapters.iter().rposition(|c| c.0 <= time);
        let picture = chapter.and_then(|i| self.pictures.get(i)?.as_ref());
        let picture = picture.map(|p| (p, fitting(p)));
        let name = chapter
            .map(|i| self.chapters[i].1)
            .filter(|name| !name.is_empty());
        let clock = if self.close {
            crate::review::exact(time)
        } else {
            format::duration(time)
        };
        let clock = plain(clock, FONT);
        let name = name.map(|name| plain(name.to_owned(), BOLD));
        let measure = |t: &text::Text| {
            Paragraph::with_text(t.as_ref())
                .min_bounds()
                .width
                .min(420.0)
        };
        let clock_width = measure(&clock);
        let name_width = name.as_ref().map_or(0.0, |n| measure(n) + 10.0);
        let words = clock_width + name_width + 22.0;
        let size = match &picture {
            Some((_, p)) => Size::new(words.max(p.width + 16.0), p.height + 38.0),
            None => Size::new(words, 30.0),
        };
        let right = viewport.x + viewport.width - size.width - 8.0;
        let left = (x - size.width / 2.0).min(right).max(viewport.x + 8.0);
        let card = Rectangle::new(Point::new(left, bounds.y - size.height - 4.0), size);
        renderer.with_layer(*viewport, |renderer| {
            quad(renderer, card, 6.0, 1.0, look(RAISED));
            if let Some((handle, size)) = picture {
                let at = Point::new(card.center_x() - size.width / 2.0, card.y + 8.0);
                let whole = Rectangle::new(at, size);
                let image = Image {
                    border_radius: 5.into(),
                    ..Image::new(handle.clone())
                };
                renderer.draw_image(image, whole, card);
            }
            let at = Point::new(
                card.center_x() - words / 2.0 + 11.0,
                card.y + card.height - 15.0,
            );
            if let Some(name) = name {
                renderer.fill_text(name, at, look(TEXT), card);
            }
            let at = Point::new(at.x + name_width, at.y);
            renderer.fill_text(clock, at, look(TEXT2), card);
        });
    }
}

impl<'a, Message: Clone + 'a> From<Timeline<'a, Message>> for Element<'a, Message> {
    fn from(timeline: Timeline<'a, Message>) -> Self {
        Self::new(timeline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_cover_the_whole_episode_without_slivers() {
        let look = (crate::theme::paint(None), Color::BLACK);
        let chapters = vec![(0.5, "Intro"), (600.0, "Yard"), (5000.0, "Past the end")];
        let line = timeline((0.0, 1000.0), chapters, vec![], None, look, |_| (), ());
        assert_eq!(line.strips(), [(0.0, 600.0), (600.0, 1000.0)]);
        let plain = timeline((0.0, 1000.0), vec![], vec![], None, look, |_| (), ());
        assert_eq!(plain.strips(), [(0.0, 1000.0)]);
    }
}
