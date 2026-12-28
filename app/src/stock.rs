//! The kinds of film that pictures of clips are shown on. They are laid over a picture when it is made
//! for the screen; what is kept of a clip, and the clip itself, stay as they are.
use crate::text as t;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Stock {
    #[default]
    Grey,
    Color,
    /// Black and white with deep shadows, in which red is brighter than to the eye.
    Contrast,
    /// A black and white print toned brown.
    Sepia,
    /// One toned blue, as films once told of the night.
    Silver,
    /// Red and green alone, as in the first films in colour.
    Two,
}

impl Stock {
    /// All of them with their tags, which are written in the settings, so they stay.
    pub const ALL: [(Stock, &str); 6] =
        [(Stock::Grey, "grey"), (Stock::Color, "color"), (Stock::Contrast, "contrast"), (Stock::Sepia, "sepia"), (Stock::Silver, "silver"), (Stock::Two, "two")];

    pub fn of(tag: &str) -> Option<Stock> {
        Stock::ALL.iter().find(|s| s.1 == tag).map(|s| s.0)
    }

    pub fn tag(self) -> &'static str {
        Stock::ALL.iter().find(|s| s.0 == self).map_or("", |s| s.1)
    }

    pub fn name(self) -> &'static str {
        match self {
            Stock::Grey => t::stock_grey(),
            Stock::Color => t::stock_color(),
            Stock::Contrast => t::stock_contrast(),
            Stock::Sepia => t::stock_sepia(),
            Stock::Silver => t::stock_silver(),
            Stock::Two => t::stock_two(),
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Stock::Grey => t::stock_grey_about(),
            Stock::Color => t::stock_color_about(),
            Stock::Contrast => t::stock_contrast_about(),
            Stock::Sepia => t::stock_sepia_about(),
            Stock::Silver => t::stock_silver_about(),
            Stock::Two => t::stock_two_about(),
        }
    }

    /// Whether what it shows is in several colours, and not in shades of one.
    pub fn is_colored(self) -> bool {
        matches!(self, Stock::Color | Stock::Two)
    }

    /// Whether it is made out of the colours of a picture, and not of its brightness alone.
    pub fn needs_color(self) -> bool {
        self.is_colored() || self == Stock::Contrast
    }

    /// A pixel of this brightness and these colours, from 0 to 255 and beyond.
    pub fn show(self, bright: f32, color: [f32; 3]) -> [u8; 3] {
        let [r, g, b] = color.map(|v| (v / 255.0).clamp(0.0, 1.0));
        let grey = (bright / 255.0).clamp(0.0, 1.0);
        let bytes = |all: [f32; 3]| all.map(|v| (v * 255.0) as u8);
        match self {
            Stock::Grey => [bright as u8; 3],
            Stock::Color => color.map(|v| v as u8),
            Stock::Contrast => bytes([harder(harder(0.42 * r + 0.5 * g + 0.08 * b, 0.9), 0.35); 3]),
            Stock::Sepia => toned(harder(grey, 0.5), [[20.0, 12.0, 7.0], [142.0, 108.0, 76.0], [250.0, 236.0, 210.0]]),
            Stock::Silver => toned(harder(grey, 0.6), [[7.0, 11.0, 18.0], [98.0, 116.0, 138.0], [236.0, 243.0, 250.0]]),
            Stock::Two => {
                let green = 0.6 * g + 0.4 * b;
                bytes([0.95 * r + 0.03, 0.93 * green + 0.05 * r, 0.9 * green + 0.03].map(|v| harder(v, 0.5)))
            }
        }
    }
}

/// More contrast around the middle, by a part of 1; black and white stay.
fn harder(v: f32, part: f32) -> f32 {
    v * (1.0 - part) + part * v * v * (3.0 - 2.0 * v)
}

/// A brightness in the colours of the shadows, the middle and the lights.
fn toned(v: f32, [dark, middle, light]: [[f32; 3]; 3]) -> [u8; 3] {
    let (from, to, part) = if v < 0.5 { (dark, middle, v * 2.0) } else { (middle, light, v * 2.0 - 1.0) };
    [0, 1, 2].map(|c| (from[c] + (to[c] - from[c]) * part) as u8)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The one that pictures of the interface are drawn with: a tag in `STOCK`.
    pub fn asked() -> Stock {
        std::env::var("STOCK").ok().and_then(|tag| Stock::of(&tag)).unwrap_or_default()
    }

    #[test]
    fn each_film_keeps_dark_and_light_apart() {
        for (stock, tag) in Stock::ALL {
            assert_eq!((Stock::of(tag), stock.tag()), (Some(stock), tag));
            let shown: Vec<[u8; 3]> = (0..=255).map(|v| stock.show(v as f32, [v as f32; 3])).collect();
            assert!((0..3).all(|c| shown.is_sorted_by_key(|p| p[c])), "{stock:?}");
            assert!(shown[0].iter().all(|v| *v < 25) && shown[255].iter().all(|v| *v > 205), "{stock:?}");
            // Too bright stays bright.
            assert_eq!(stock.show(400.0, [400.0; 3]), stock.show(255.0, [255.0; 3]));
        }
        assert_eq!(Stock::of("other"), None);
    }

    #[test]
    fn only_some_films_tell_colours_apart() {
        // Of the same brightness.
        let (red, blue) = ([200.0, 20.0, 20.0], [20.0, 57.0, 183.0]);
        for (stock, _) in Stock::ALL {
            assert_eq!(stock.show(58.0, red) != stock.show(58.0, blue), stock.needs_color(), "{stock:?}");
            let [r, g, b] = stock.show(58.0, red);
            assert_eq!(r > g.max(b) + 60, stock.is_colored(), "{stock:?}");
        }
    }
}
