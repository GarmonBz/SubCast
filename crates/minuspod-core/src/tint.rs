//! The colours that a podcast's cover lends to the app.

/// Red, green and blue.
pub type Rgb = [u8; 3];

/// What to paint with beside one cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoverPaint {
    /// Buttons and the part that has been heard.
    pub fill: Rgb,
    /// What is written on `fill`.
    pub on: Rgb,
    /// The same colour for text and icons on the page.
    pub ink: Rgb,
    /// The top of the page behind the cover. It fades into the usual background.
    pub back: Rgb,
}

const DARK: [Rgb; 3] = [[0x15, 0x18, 0x1D], [0x27, 0x2C, 0x34], [0xB4, 0xBB, 0xC6]];
const LIGHT: [Rgb; 3] = [[0xE9, 0xEC, 0xF2], [0xDF, 0xE4, 0xEC], [0x45, 0x4D, 0x59]];
/// For covers without a colour.
const GREY: Rgb = [0x7A, 0x82, 0x8E];
const BINS: usize = 24;

fn hsl([r, g, b]: Rgb) -> (f32, f32, f32) {
    let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (light, span) = ((max + min) / 2.0, max - min);
    if span <= 0.0 {
        return (0.0, 0.0, light);
    }
    let strong = span / (1.0 - (2.0 * light - 1.0).abs()).max(0.001);
    let hue = if max == r {
        ((g - b) / span).rem_euclid(6.0)
    } else if max == g {
        (b - r) / span + 2.0
    } else {
        (r - g) / span + 4.0
    };
    (hue / 6.0, strong.min(1.0), light)
}

fn rgb(hue: f32, strong: f32, light: f32) -> Rgb {
    let span = (1.0 - (2.0 * light - 1.0).abs()) * strong;
    let part = |n: f32| {
        let k = (n + hue * 6.0).rem_euclid(6.0);
        let v = light - span / 2.0 + span * (2.0 - (k - 3.0).abs()).clamp(0.0, 1.0);
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    // Each colour is at its fullest a third of the way round from the others.
    [part(3.0), part(1.0), part(5.0)]
}

fn luminance(c: Rgb) -> f32 {
    let [r, g, b] = c.map(|v| {
        let v = f32::from(v) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let part = |i: usize| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8;
    [part(0), part(1), part(2)]
}

/// The colour that stands out most on a cover. None if it is black, white or grey.
pub fn cover_color(pixels: impl IntoIterator<Item = Rgb>) -> Option<Rgb> {
    let mut bins = [(0.0_f32, [0.0_f32; 3]); BINS];
    let mut all = 0.0;
    for p in pixels {
        all += 1.0;
        let (max, min) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
        let colour = f32::from(max - min) / 255.0;
        if colour < 0.16 {
            continue;
        }
        let bin = &mut bins[(hsl(p).0 * BINS as f32) as usize % BINS];
        bin.0 += colour;
        for (sum, v) in bin.1.iter_mut().zip(p) {
            *sum += f32::from(v) * colour;
        }
    }
    // A hue at the edge of two bins counts as much as any other.
    let around =
        |i: usize| bins[i].0 + (bins[(i + 1) % BINS].0 + bins[(i + BINS - 1) % BINS].0) / 2.0;
    let best = (0..BINS).max_by(|a, b| around(*a).total_cmp(&around(*b)))?;
    let (weight, sum) = bins[best];
    (weight > 0.0 && around(best) > all * 0.02).then(|| sum.map(|v| (v / weight).round() as u8))
}

/// `color` is the cover's, and `accent` the listener's own choice, for covers that have none.
pub fn cover_paint(color: Option<Rgb>, accent: Rgb, light: bool) -> CoverPaint {
    let [page, raised, text] = if light { LIGHT } else { DARK };
    let (hue, strong, bright) = hsl(color.unwrap_or(accent));
    // Strong enough to be seen as a colour, and not so strong that it glares.
    let strong = strong.clamp(0.5, 0.95);
    // What is written on it is white or nearly black, whichever is easier to read.
    let written = |fill: Rgb| {
        let dark = mix([0, 0, 0], fill, 0.08);
        let white = [255; 3];
        if contrast(fill, white) >= contrast(fill, dark) {
            white
        } else {
            dark
        }
    };
    // Goes on from the cover's own brightness until it can be told from the page.
    let enough = |against: Rgb, wanted: f32, button: bool| {
        let mut bright = bright.clamp(0.3, 0.55);
        loop {
            let c = rgb(hue, strong, bright);
            let clear = contrast(c, against) >= wanted;
            let readable = !button || contrast(c, written(c)) >= 4.5;
            if clear && readable || !(0.05..=0.95).contains(&bright) {
                return c;
            }
            bright += if light { -0.01 } else { 0.01 };
        }
    };
    let fill = enough(page, 3.6, true);
    let ink = enough(raised, 4.5, false);
    let on = written(fill);
    let mut share = 0.5;
    let source = color.map_or(GREY, |_| rgb(hue, strong, bright.clamp(0.3, 0.55)));
    let back = loop {
        let c = mix(page, source, share);
        if contrast(c, text) >= 4.5 || share <= 0.0 {
            break c;
        }
        share -= 0.02;
    };
    CoverPaint {
        fill,
        on,
        ink,
        back,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_way_there_and_back() {
        for c in [
            [214, 102, 0],
            [15, 124, 112],
            [179, 38, 30],
            [40, 60, 200],
            [200, 60, 190],
        ] {
            let (h, s, l) = hsl(c);
            let back = rgb(h, s, l);
            assert!(
                c.iter().zip(back).all(|(a, b)| a.abs_diff(b) <= 1),
                "{c:?} {back:?}"
            );
        }
    }

    #[test]
    fn the_strongest_colour_of_a_cover_wins_and_grey_has_none() {
        let orange = [214, 102, 0];
        let cover = std::iter::repeat_n([20, 20, 20], 600)
            .chain(std::iter::repeat_n(orange, 300))
            .chain(std::iter::repeat_n([30, 60, 200], 100));
        assert_eq!(cover_color(cover), Some(orange));
        assert_eq!(cover_color(std::iter::repeat_n([90, 92, 95], 100)), None);
        assert_eq!(cover_color([]), None);
    }

    #[test]
    fn everything_can_be_read_beside_every_cover() {
        let accent = [0x4A, 0x9A, 0xEB];
        for light in [false, true] {
            let [page, raised, text] = if light { LIGHT } else { DARK };
            let mut colors = vec![
                None,
                Some([255, 255, 0]),
                Some([0, 0, 60]),
                Some([250, 210, 220]),
            ];
            colors.extend((0..36).map(|i| Some(rgb(i as f32 / 36.0, 0.9, 0.45))));
            for c in colors {
                let p = cover_paint(c, accent, light);
                assert!(contrast(p.fill, page) >= 3.5, "{c:?} {p:?}");
                assert!(contrast(p.on, p.fill) >= 4.5, "{c:?} {p:?}");
                assert!(contrast(p.ink, raised) >= 4.5, "{c:?} {p:?}");
                assert!(contrast(text, p.back) >= 4.5, "{c:?} {p:?}");
            }
        }
    }
}
