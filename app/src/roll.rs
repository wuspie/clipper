//! A time whose digits roll to their new values like those of a counter.
use std::time::Instant;

use cpui::accesskit::Role;
use cpui::{Font, FontWeight, Rect, Ui};

use crate::look::{BLACK, WHITE};

#[derive(Default)]
pub struct Rolling {
    /// What each place shows, from the right, between two digits while it rolls, and how fast that
    /// changes.
    places: Vec<(f32, f32)>,
    last: Option<Instant>,
}

impl Rolling {
    /// The time on a white pill.
    pub fn show(&mut self, ui: &mut Ui<'_>, text: &str) {
        let mut font = Font::ui(12.0);
        (font.weight, font.tabular_nums) = (FontWeight(600), true);
        let widths: Vec<f32> = text.chars().map(|c| ui.font_system().measure(font, c.encode_utf8(&mut [0; 4]))).collect();
        let now = Instant::now();
        let dt = self.last.replace(now).map_or(0.0, |t| (now - t).as_secs_f32().min(0.034));
        let still = ui.theme().motion == 0.0;
        let mut moving = false;
        let shown: Vec<(char, f32)> = text
            .chars()
            .rev()
            .enumerate()
            .map(|(i, c)| {
                let to = c.to_digit(10).map_or(0.0, |d| d as f32);
                if self.places.len() <= i {
                    self.places.push((to, 0.0));
                }
                // A spring without bounce, as elsewhere.
                const STIFF: f32 = 25.0;
                let (at, speed) = self.places[i];
                let (far, left) = (at - to, (-STIFF * dt).exp());
                let pull = (speed + STIFF * far) * dt;
                let (far, speed) = ((far + pull) * left, (speed - STIFF * pull) * left);
                let there = still || far.abs() < 0.01 && speed.abs() < 0.1;
                self.places[i] = if there { (to, 0.0) } else { (to + far, speed) };
                moving |= !there;
                (c, self.places[i].0.max(0.0))
            })
            .collect();
        self.places.truncate(shown.len());
        let width = widths.iter().sum::<f32>() + 18.0;
        ui.canvas(width, 20).pointer_events_none().aria_label(text).aria_role(Role::Label).paint(|p| {
            p.rounded(Rect::new(0.0, 0.0, width, 20.0), 10.0, WHITE);
            let mut x = 9.0;
            for ((c, at), w) in shown.iter().rev().zip(&widths) {
                if c.is_ascii_digit() {
                    let (digit, part) = (at.floor(), at.fract());
                    for (d, y) in [(digit, -part), (digit + 1.0, 1.0 - part)] {
                        if y.abs() < 0.99 {
                            p.text(font, (x, 2.5 + y * 15.0), d as u32 % 10, BLACK.alpha(1.0 - y.abs()));
                        }
                    }
                } else {
                    p.text(font, (x, 2.5), c, BLACK);
                }
                x += w;
            }
        });
        if moving {
            ui.request_repaint();
        }
    }
}
