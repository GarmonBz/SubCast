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

use minuspod_core::{Marks, TabStyle, chapter_marks};

use crate::{
    format,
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

pub struct Timeline<'a, Message> {
    at: f64,
    length: f64,
    /// Where each chapter starts, and its name.
    chapters: Vec<(f64, &'a str)>,
    bookmarks: Vec<f64>,
    /// The sound as heard and as not heard.
    sound: Option<[Handle; 2]>,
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
        bookmarks,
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
    hovered: bool,
}

impl<Message> Timeline<'_, Message> {
    fn time_at(&self, x: f32, bounds: Rectangle) -> f64 {
        let part = ((x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
        f64::from(part) * self.length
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
        Size::new(Length::Fill, Length::Fixed(HEIGHT))
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, HEIGHT)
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
                    state.dragging = true;
                    shell.publish((self.on_drag)(self.time_at(at.x, bounds)));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.dragging => {
                state.dragging = false;
                shell.publish(self.on_drop.clone());
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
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
        let dragging = tree.state.downcast_ref::<State>().dragging;
        if dragging || cursor.is_over(layout.bounds()) {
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
        let dragging = tree.state.downcast_ref::<State>().dragging;
        let mouse = if dragging {
            cursor.land().position()
        } else {
            cursor.position_over(bounds)
        };
        let mouse = mouse.map(|at| self.time_at(at.x, bounds));
        let x = |time: f64| bounds.x + (time / self.length).clamp(0.0, 1.0) as f32 * bounds.width;
        // The middle of the sound.
        let middle = bounds.y + ABOVE + WAVE / 2.0;
        let heard = x(self.at);
        let area = |from: f32, to: f32, height: f32| Rectangle {
            x: from,
            y: middle - height / 2.0,
            width: (to - from).max(0.0),
            height,
        };
        let (start, end) = (bounds.x, bounds.x + bounds.width);
        let strips = self.strips();
        let under = strips
            .iter()
            .find(|(from, to)| mouse.is_some_and(|m| m >= *from && m < *to));
        if let Some((from, to)) = under {
            let light = look(TEXT).scale_alpha(0.08);
            quad(renderer, area(x(*from), x(*to), WAVE), 3.0, 0.0, light);
        }
        if let Some([done, rest]) = &self.sound {
            let whole = area(start, end, WAVE);
            let mut part = |handle: &Handle, clip| {
                renderer.draw_image(Image::new(handle.clone()), whole, clip);
            };
            part(rest, area(heard, end, WAVE));
            part(done, area(start, heard, WAVE));
        } else {
            quad(
                renderer,
                area(start, end, RAIL),
                RAIL / 2.0,
                0.0,
                self.paint.rest,
            );
            let done = area(start, heard, RAIL);
            quad(renderer, done, RAIL / 2.0, 0.0, self.paint.fill);
        }
        // A layer of its own, or it would lie under the picture.
        renderer.with_layer(*viewport, |renderer| {
            self.draw_marks(renderer, bounds);
            for at in &self.bookmarks {
                let at = Point::new(x(*at) - 3.0, bounds.y);
                quad(
                    renderer,
                    Rectangle::new(at, Size::new(6.0, 6.0)),
                    3.0,
                    0.0,
                    look(CUT),
                );
            }
            if self.sound.is_some() {
                let wide = if mouse.is_some() { 3.0 } else { 2.0 };
                let line = area(heard - wide / 2.0, heard + wide / 2.0, WAVE + 2.0);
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
    fn marks(&self, width: f32) -> Marks {
        let starts: Vec<f64> = self.chapters.iter().map(|c| c.0).collect();
        // Without a length there are no times either.
        let length = if self.length > 1.0 { self.length } else { 0.0 };
        chapter_marks(&starts, length, width, &STYLE)
    }

    /// The lines of the chapters, their tabs, and the times.
    fn draw_marks(&self, renderer: &mut Renderer, bounds: Rectangle) {
        let marks = self.marks(bounds.width);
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
        for time in &marks.times {
            let place = Rectangle {
                x: bounds.x + time.center - 30.0,
                y: row,
                width: 60.0,
                height: TAB,
            };
            write(renderer, &time.text, 11.0, FONT, place, look(TEXT2));
        }
    }

    /// The chapter's name and the time, above the mouse.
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
        let chapter = self.chapters.iter().rfind(|c| c.0 <= time);
        let name = chapter.map(|c| c.1).filter(|name| !name.is_empty());
        let clock = plain(format::duration(time), FONT);
        let name = name.map(|name| plain(name.to_owned(), BOLD));
        let measure = |t: &text::Text| {
            Paragraph::with_text(t.as_ref())
                .min_bounds()
                .width
                .min(420.0)
        };
        let clock_width = measure(&clock);
        let name_width = name.as_ref().map_or(0.0, |n| measure(n) + 10.0);
        let size = Size::new(clock_width + name_width + 22.0, 30.0);
        let right = viewport.x + viewport.width - size.width - 8.0;
        let left = (x - size.width / 2.0).min(right).max(viewport.x + 8.0);
        let card = Rectangle::new(Point::new(left, bounds.y - size.height - 4.0), size);
        renderer.with_layer(*viewport, |renderer| {
            quad(renderer, card, 6.0, 1.0, look(RAISED));
            let at = Point::new(left + 11.0, card.center_y());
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
