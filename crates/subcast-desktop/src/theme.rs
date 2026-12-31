//! Colours and widget styles from the FigCraft design (its Dark and Light variable modes).

use iced::{
    Background, Border, Color, Font, Radians, Theme,
    font::Weight,
    gradient::Linear,
    theme::Palette,
    widget::{button, container, progress_bar, slider, svg, text},
};

use minuspod_core::{CoverColor, cover_paint};

use crate::config::Accent;

thread_local! {
    /// Whether the light colours are on. The window lives on one thread.
    static LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static CHOSEN: std::cell::Cell<Accent> = const { std::cell::Cell::new(Accent::Blue) };
}

pub fn set_accent(accent: Accent) {
    CHOSEN.set(accent);
}

/// What an accent looks like now, and what is written on it.
pub fn accent(accent: Accent) -> (Color, Color) {
    let dark = match accent {
        Accent::Blue => (ACCENT, ON_ACCENT),
        Accent::Green => (
            Color::from_rgb8(0x45, 0xB0, 0x68),
            Color::from_rgb8(0x04, 0x22, 0x0E),
        ),
        Accent::Red => (
            Color::from_rgb8(0xF0, 0x68, 0x5F),
            Color::from_rgb8(0x33, 0x04, 0x07),
        ),
        Accent::Purple => (
            Color::from_rgb8(0xAC, 0x80, 0xEA),
            Color::from_rgb8(0x1C, 0x08, 0x40),
        ),
    };
    let light = match accent {
        Accent::Blue => Color::from_rgb8(0x14, 0x59, 0xB0),
        Accent::Green => Color::from_rgb8(0x17, 0x66, 0x2F),
        Accent::Red => Color::from_rgb8(0xB4, 0x1C, 0x2B),
        Accent::Purple => Color::from_rgb8(0x6D, 0x35, 0xC4),
    };
    if LIGHT.get() {
        (light, Color::WHITE)
    } else {
        dark
    }
}

pub fn set_light(on: bool) {
    LIGHT.set(on);
}

const DARK_TO_LIGHT: [(Color, Color); 15] = [
    (BG, Color::from_rgb8(0xE9, 0xEC, 0xF2)),
    (SURFACE, Color::from_rgb8(0xFB, 0xFC, 0xFD)),
    (RAISED, Color::from_rgb8(0xDF, 0xE4, 0xEC)),
    (LINE, Color::from_rgb8(0xBC, 0xC3, 0xCE)),
    (TEXT, Color::from_rgb8(0x15, 0x18, 0x1D)),
    (TEXT2, Color::from_rgb8(0x45, 0x4D, 0x59)),
    (TEXT3, Color::from_rgb8(0x5B, 0x64, 0x71)),
    (CUT, Color::from_rgb8(0x64, 0x40, 0xC0)),
    (STAR, Color::from_rgb8(0x8A, 0x65, 0x00)),
    (OK, Color::from_rgb8(0x25, 0x6B, 0x36)),
    (DANGER_TEXT, Color::from_rgb8(0xB3, 0x26, 0x1E)),
    (place::NEW, Color::from_rgb8(0x64, 0x40, 0xC0)),
    (place::DISCOVER, Color::from_rgb8(0x00, 0x6B, 0x60)),
    (place::UP_NEXT, Color::from_rgb8(0x00, 0x65, 0x8A)),
    (place::IN_PROGRESS, Color::from_rgb8(0x9A, 0x45, 0x00)),
];

/// The rest of the code names the dark colours and the blue accent. This gives what to paint with,
/// for the chosen accent and look.
pub fn look(color: Color) -> Color {
    let same = |c: &Color| (c.r, c.g, c.b) == (color.r, color.g, color.b);
    let chosen = accent(CHOSEN.get());
    // Cuts are violet, which nobody could tell from a purple accent.
    let cut = accent(Accent::Blue).0;
    let special = [
        (ACCENT, Some(chosen.0)),
        (ON_ACCENT, Some(chosen.1)),
        (CUT, (CHOSEN.get() == Accent::Purple).then_some(cut)),
    ];
    if let Some((_, Some(to))) = special.iter().find(|(c, _)| same(c)) {
        return Color { a: color.a, ..*to };
    }
    if !LIGHT.get() {
        return color;
    }
    let more = [
        (place::PLAYLISTS, Color::from_rgb8(0xA3, 0x19, 0x5B)),
        (place::FILES, Color::from_rgb8(0x3E, 0x66, 0x12)),
        (place::PROCESSING, Color::from_rgb8(0x3F, 0x52, 0xC4)),
        (place::SYNC, Color::from_rgb8(0x00, 0x6C, 0x48)),
    ];
    let all = DARK_TO_LIGHT.iter().chain(&more);
    let mut found = all.filter(|(dark, _)| same(dark));
    found.next().map_or(color, |(_, light)| Color {
        a: color.a,
        ..*light
    })
}

/// A choice that shows its colour, with a ring in it while it is chosen.
pub fn swatch(color: Color, chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let base = btn(Kind::Secondary)(theme, status);
        let ring = if chosen { color } else { look(LINE) };
        let width = if chosen { 2 } else { 1 };
        button::Style {
            border: Border::default().rounded(6).width(width).color(ring),
            ..base
        }
    }
}

pub const FONT: Font = Font::with_name("Segoe UI");
pub const BOLD: Font = Font {
    weight: Weight::Semibold,
    ..FONT
};

pub const BG: Color = Color::from_rgb8(0x15, 0x18, 0x1D);
pub const SURFACE: Color = Color::from_rgb8(0x1C, 0x20, 0x26);
pub const RAISED: Color = Color::from_rgb8(0x27, 0x2C, 0x34);
pub const LINE: Color = Color::from_rgb8(0x43, 0x4B, 0x57);
pub const TEXT: Color = Color::from_rgb8(0xF3, 0xF4, 0xF6);
pub const TEXT2: Color = Color::from_rgb8(0xB4, 0xBB, 0xC6);
pub const TEXT3: Color = Color::from_rgb8(0x8D, 0x96, 0xA4);
pub const ACCENT: Color = Color::from_rgb8(0x4A, 0x9A, 0xEB);
pub const ON_ACCENT: Color = Color::from_rgb8(0x04, 0x16, 0x2A);
pub const CUT: Color = Color::from_rgb8(0xA9, 0x7F, 0xE6);
/// Stars, like their page in the menu.
pub const STAR: Color = place::SAVED;
pub const OK: Color = Color::from_rgb8(0x45, 0xB0, 0x68);
pub const DANGER: Color = Color::from_rgb8(0xD8, 0x43, 0x3B);
pub const DANGER_TEXT: Color = Color::from_rgb8(0xF2, 0x68, 0x5F);

/// One colour for each place in the menu.
pub mod place {
    use iced::Color;

    pub const PODCASTS: Color = super::ACCENT;
    pub const DISCOVER: Color = Color::from_rgb8(0x2B, 0xA8, 0x98);
    pub const NEW: Color = Color::from_rgb8(0x9A, 0x6B, 0xDB);
    pub const UP_NEXT: Color = Color::from_rgb8(0x35, 0xA5, 0xCF);
    pub const IN_PROGRESS: Color = Color::from_rgb8(0xE0, 0x82, 0x3A);
    pub const SAVED: Color = Color::from_rgb8(0xF2, 0xBF, 0x30);
    pub const DOWNLOADS: Color = super::OK;
    pub const PLAYLISTS: Color = Color::from_rgb8(0xD9, 0x56, 0x8F);
    pub const HISTORY: Color = Color::from_rgb8(0x9A, 0x6B, 0xDB);
    pub const STATS: Color = Color::from_rgb8(0xE0, 0x82, 0x3A);
    pub const FILES: Color = Color::from_rgb8(0x7D, 0xAF, 0x3E);
    pub const SETTINGS: Color = super::TEXT2;
    pub const PROCESSING: Color = Color::from_rgb8(0x6A, 0x80, 0xE6);
    pub const PUBLISHERS: Color = IN_PROGRESS;
    pub const SYNC: Color = Color::from_rgb8(0x2F, 0xA8, 0x76);
}

/// A framed part of a page.
pub fn card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(look(BG).into()),
        border: Border::default().rounded(10).width(1).color(look(LINE)),
        ..container::Style::default()
    }
}

/// A menu item, whose icon has the colour. It lies on grey while its page is open.
pub fn menu_place(open: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let share = if open { 1.0 } else { 0.5 };
        button::Style {
            background: (open || hover).then(|| mix(look(BG), look(RAISED), share).into()),
            text_color: look(if open || hover { TEXT } else { TEXT2 }),
            border: Border::default().rounded(6),
            ..Default::default()
        }
    }
}

pub fn theme<S>(_: &S) -> Theme {
    let palette = Palette {
        background: look(BG),
        text: look(TEXT),
        primary: look(ACCENT),
        success: look(OK),
        warning: look(ACCENT),
        danger: DANGER,
    };
    Theme::custom("SubCast", palette)
}

pub fn ink(color: Color) -> impl Fn(&Theme) -> text::Style {
    move |_| text::Style {
        color: Some(look(color)),
    }
}

pub fn tint(color: Color) -> impl Fn(&Theme, svg::Status) -> svg::Style {
    move |_, _| svg::Style {
        color: Some(look(color)),
    }
}

pub fn panel(color: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        container::Style::default()
            .background(look(color))
            .border(Border::default().rounded(radius))
    }
}

/// What a cover lends to the controls beside it. These colours fit the look already.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paint {
    /// Buttons, and what has been heard.
    pub fill: Color,
    /// What is written on `fill`.
    pub on: Color,
    /// For text and icons on the page.
    pub ink: Color,
    /// What has not been heard yet.
    pub rest: Color,
    /// The top of a page.
    pub back: Color,
    /// The chapters.
    pub mark: Color,
    /// What is written on `mark`.
    pub on_mark: Color,
}

/// For a cover of this colour, or for one without any.
pub fn paint(color: Option<CoverColor>) -> Paint {
    let [r, g, b, _] = look(ACCENT).into_rgba8();
    let p = cover_paint(color, [r, g, b], LIGHT.get());
    let all = [p.fill, p.on, p.ink, p.back, p.mark, p.on_mark];
    let [fill, on, ink, back, mark, on_mark] = all.map(|[r, g, b]| Color::from_rgb8(r, g, b));
    let grey = if LIGHT.get() {
        Color::from_rgb8(0x8A, 0x93, 0xA1)
    } else {
        Color::from_rgb8(0x6A, 0x72, 0x80)
    };
    Paint {
        fill,
        on,
        ink,
        rest: mix(fill, grey, 0.82),
        back,
        mark,
        on_mark,
    }
}

/// A page that begins in the colour of a cover and ends in the usual background.
pub fn fade(back: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let end = look(SURFACE);
        let down = Linear::new(Radians(std::f32::consts::PI))
            .add_stop(0.0, back)
            .add_stop(0.45, mix(back, end, 0.64))
            .add_stop(1.0, end);
        container::Style::default().background(down)
    }
}

/// The same for a colour that is right already.
pub fn plain(color: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        container::Style::default()
            .background(color)
            .border(Border::default().rounded(radius))
    }
}

pub fn dialog(_: &Theme) -> container::Style {
    let border = Border::default().rounded(12).width(1).color(look(LINE));
    container::Style::default()
        .background(look(RAISED))
        .border(border)
}

pub fn bar(color: Color) -> impl Fn(&Theme) -> progress_bar::Style {
    move |_| progress_bar::Style {
        background: look(LINE).into(),
        bar: look(color).into(),
        border: Border::default().rounded(2),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Secondary,
    Danger,
    /// No fill until hovered. `true` keeps it filled, for the current page.
    Quiet(bool),
    /// Like the primary one, in the colour of a cover.
    Cover(Paint),
}

pub fn btn(kind: Kind) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (fill, ink) = match kind {
            Kind::Primary | Kind::Cover(_) => (ACCENT, ON_ACCENT),
            Kind::Secondary => (RAISED, TEXT),
            Kind::Danger => (DANGER, Color::WHITE),
            Kind::Quiet(true) => (RAISED, TEXT),
            Kind::Quiet(false) => (Color::TRANSPARENT, TEXT2),
        };
        let (fill, ink) = match kind {
            Kind::Cover(paint) => (paint.fill, paint.on),
            _ => (look(fill), look(ink)),
        };
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let fill = match (kind, hover) {
            (Kind::Quiet(_), true) => look(RAISED),
            (_, true) => mix(fill, Color::WHITE, 0.12),
            _ => fill,
        };
        let faded = status == button::Status::Disabled;
        let border = Border::default().rounded(6);
        button::Style {
            background: Some(Background::Color(if faded {
                fill.scale_alpha(0.4)
            } else {
                fill
            })),
            text_color: if faded { ink.scale_alpha(0.5) } else { ink },
            border: if kind == Kind::Secondary {
                border.width(1).color(look(LINE))
            } else {
                border
            },
            ..Default::default()
        }
    }
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let f = |a: f32, b: f32| a + (b - a) * t;
    Color {
        r: f(a.r, b.r),
        g: f(a.g, b.g),
        b: f(a.b, b.b),
        a: a.a,
    }
}

/// A secondary button that stands out by its edge.
pub fn framed(theme: &Theme, status: button::Status) -> button::Style {
    let base = btn(Kind::Secondary)(theme, status);
    button::Style {
        border: base.border.color(look(ACCENT)),
        ..base
    }
}

/// The box around the speed, which is a button without an icon.
pub fn outlined(theme: &Theme, status: button::Status) -> button::Style {
    let base = btn(Kind::Quiet(false))(theme, status);
    button::Style {
        border: Border::default().rounded(5).width(1.5).color(look(TEXT3)),
        text_color: look(TEXT),
        ..base
    }
}

/// The number on the Up next button.
pub fn badge(paint: Paint) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        container::Style::default()
            .background(paint.fill)
            .color(paint.on)
            .border(Border::default().rounded(8))
    }
}

/// A word with a line around it, in the colour of the cover's second one.
pub fn tag(paint: Paint) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let line = Border::default().rounded(4).width(1.0).color(paint.mark);
        container::Style::default().border(line)
    }
}

/// The large play button, which is a circle with this radius.
pub fn round(radius: f32, paint: Paint) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| button::Style {
        border: Border::default().rounded(radius),
        ..btn(Kind::Cover(paint))(theme, status)
    }
}

/// A line of a menu, which is a raised surface already.
pub fn menu_item(_: &Theme, status: button::Status) -> button::Style {
    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: hover.then_some(Background::Color(look(LINE))),
        text_color: look(TEXT),
        border: Border::default().rounded(5),
        ..Default::default()
    }
}

/// For volume and speed.
pub fn small(_: &Theme, _: slider::Status) -> slider::Style {
    slider::Style {
        rail: slider::Rail {
            backgrounds: (look(TEXT).into(), look(LINE).into()),
            width: 4.0,
            border: Border::default().rounded(2),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 6.0 },
            background: look(TEXT).into(),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (a.relative_luminance(), b.relative_luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_accent_can_be_read_and_told_from_cuts() {
        for light in [false, true] {
            set_light(light);
            for a in [Accent::Blue, Accent::Green, Accent::Red, Accent::Purple] {
                set_accent(a);
                let ink = look(ACCENT);
                assert!(contrast(ink, look(ON_ACCENT)) >= 4.5, "{a:?}");
                for ground in [BG, SURFACE, RAISED] {
                    assert!(contrast(ink, look(ground)) >= 4.5, "{a:?} {light}");
                }
                let cut = look(CUT);
                let apart = (ink.r - cut.r).abs() + (ink.g - cut.g).abs() + (ink.b - cut.b).abs();
                assert!(apart > 0.3, "{a:?} {light} {apart}");
            }
        }
        set_light(false);
        set_accent(Accent::Blue);
    }
}
