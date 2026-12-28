//! The seek bar. It shows how the episode sounds, with a red mark where each chapter starts, whose
//! name shows while the mouse is on it, and a dot for each bookmark. While nothing is known about
//! the sound it is a plain bar.

use iced::{
    Border, Color, Element, Event, Length, Pixels, Point, Rectangle, Renderer, Size, Theme,
    advanced::{
        Clipboard, Layout, Renderer as _, Shell, Widget,
        image::{Handle, Image, Renderer as _},
        layout, mouse, renderer,
        text::{self, Paragraph as _, Renderer as _},
        widget::{Tree, tree},
    },
    alignment,
};

use crate::{
    format,
    theme::{BOLD, CUT, FONT, LINE, Paint, RAISED, TEXT, TEXT2, look},
};

const HEIGHT: f32 = 50.0;
/// The sound itself. The marks of the chapters stand out above it.
const WAVE: f32 = 42.0;
const RAIL: f32 = 5.0;
/// Between two chapters.
const GAP: f32 = 6.0;
const HANDLE: f32 = 7.0;
/// Where a chapter starts.
const MARK: Color = Color::from_rgb8(0xFF, 0x33, 0x41);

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
        // Everything is around this line. The marks reach a little higher.
        let middle = bounds.y + HEIGHT - WAVE / 2.0;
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
            for (from, _) in strips.iter().skip(1) {
                let at = x(*from).round();
                let high = if self.sound.is_some() { WAVE } else { 16.0 };
                let gap = area(at - GAP / 2.0, at + GAP / 2.0, high);
                quad(renderer, gap, 0.0, 0.0, self.ground);
                let top = gap.y - 4.0;
                let line = Rectangle::new(Point::new(at - 1.0, top), Size::new(2.0, high + 4.0));
                quad(renderer, line, 0.0, 0.0, MARK);
                let tab = Rectangle::new(Point::new(at - 3.5, top - 3.0), Size::new(7.0, 5.0));
                quad(renderer, tab, 1.0, 0.0, MARK);
            }
            for at in &self.bookmarks {
                let at = Point::new(x(*at) - 3.0, bounds.y + 1.0);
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
