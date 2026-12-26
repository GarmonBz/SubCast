//! How loud a passage is over time, with the cut on it. Both ends of the cut can be dragged.

use iced::{
    Element, Event, Length, Point, Rectangle, Renderer, Size, Theme,
    advanced::{
        Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, renderer,
        widget::{Tree, tree},
    },
};

use crate::theme::{CUT, RAISED, TEXT, TEXT3, look};

const HEIGHT: f32 = 120.0;
/// One bar and the space after it.
const BAR: f32 = 5.0;

pub struct Wave<'a, Message> {
    loud: &'a [f32],
    /// The passage and the cut in it, in seconds.
    window: (f64, f64),
    cut: (f64, f64),
    at: Option<f64>,
    /// Whether it is the start that moves, and where to.
    on_move: Box<dyn Fn(bool, f64) -> Message + 'a>,
}

pub fn wave<'a, Message>(
    loud: &'a [f32],
    window: (f64, f64),
    cut: (f64, f64),
    at: Option<f64>,
    on_move: impl Fn(bool, f64) -> Message + 'a,
) -> Wave<'a, Message> {
    Wave {
        loud,
        window,
        cut,
        at,
        on_move: Box::new(on_move),
    }
}

/// Which end is being dragged: true for the start.
#[derive(Default)]
struct State(Option<bool>);

impl<Message> Wave<'_, Message> {
    fn time_at(&self, x: f32, bounds: Rectangle) -> f64 {
        let part = ((x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
        self.window.0 + f64::from(part) * (self.window.1 - self.window.0)
    }
}

fn fill(renderer: &mut Renderer, bounds: Rectangle, radius: f32, color: iced::Color) {
    let quad = renderer::Quad {
        bounds,
        border: iced::Border::default().rounded(radius),
        ..Default::default()
    };
    renderer.fill_quad(quad, color);
}

/// The loudest of each of `bars` equal parts.
fn bars(loud: &[f32], bars: usize) -> Vec<f32> {
    let n = bars.min(loud.len());
    let part = |i: usize| {
        let (from, to) = (i * loud.len() / n, (i + 1) * loud.len() / n);
        loud[from..to].iter().fold(0.0, |a: f32, b| a.max(*b))
    };
    (0..n).map(part).collect()
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for Wave<'_, Message> {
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
        let State(moving) = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(at) = cursor.position_over(bounds) {
                    let time = self.time_at(at.x, bounds);
                    // Takes the nearer end.
                    let start = (time - self.cut.0).abs() < (time - self.cut.1).abs();
                    *moving = Some(start);
                    shell.publish((self.on_move)(start, time));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => *moving = None,
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let (Some(start), Some(at)) = (*moving, cursor.land().position()) {
                    shell.publish((self.on_move)(start, self.time_at(at.x, bounds)));
                }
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
        if tree.state.downcast_ref::<State>().0.is_some() || cursor.is_over(layout.bounds()) {
            mouse::Interaction::ResizingHorizontally
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let all = layout.bounds();
        let span = (self.window.1 - self.window.0).max(0.001);
        let x = |t: f64| {
            all.x + ((t - self.window.0) / span).clamp(0.0, 1.0) as f32 * (all.width - 2.0)
        };
        let post = |t: f64| Rectangle::new(Point::new(x(t), all.y), Size::new(2.0, all.height));
        fill(renderer, all, 8.0, look(RAISED));
        let loud = bars(self.loud, (all.width / BAR) as usize);
        let wide = all.width / loud.len().max(1) as f32;
        for (i, part) in loud.iter().enumerate() {
            let height = part.clamp(0.02, 1.0) * all.height * 0.85;
            let at = Point::new(all.x + i as f32 * wide, all.center_y() - height / 2.0);
            let bar = Rectangle::new(at, Size::new(wide * 0.6, height));
            fill(renderer, bar, wide * 0.3, look(TEXT3));
        }
        // On top, or the bars would hide it.
        renderer.with_layer(*viewport, |renderer| {
            let (from, to) = (x(self.cut.0), x(self.cut.1));
            let inside = Rectangle::new(
                Point::new(from, all.y),
                Size::new((to - from).max(0.0), all.height),
            );
            fill(renderer, inside, 0.0, look(CUT).scale_alpha(0.22));
            for t in [self.cut.0, self.cut.1] {
                fill(renderer, post(t), 0.0, look(CUT));
                let at = Point::new(x(t) - 5.0, all.center_y() - 15.0);
                let grip = Rectangle::new(at, Size::new(12.0, 30.0));
                fill(renderer, grip, 6.0, look(CUT));
            }
            if let Some(at) = self.at {
                fill(renderer, post(at), 0.0, look(TEXT));
            }
        });
    }
}

impl<'a, Message: Clone + 'a> From<Wave<'a, Message>> for Element<'a, Message> {
    fn from(wave: Wave<'a, Message>) -> Self {
        Self::new(wave)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_loud_moment_gets_lost_between_bars() {
        let loud = [0.1, 0.9, 0.2, 0.3, 0.0, 0.4, 0.1];
        assert_eq!(bars(&loud, 3), [0.9, 0.3, 0.4]);
        assert_eq!(bars(&loud, 100), loud);
        assert!(bars(&[], 100).is_empty());
    }
}
