//! The film on the statistics page: the latest clips, one frame of each, which runs slowly by while
//! the window is in front.
use std::time::{Duration, Instant};

use cpui::{Bitmap, FillRule, Path, Rect, Sizing, Ui};

use crate::look::{self, BLACK, PICKED, SURFACE};
use crate::text as t;

/// How many clips are on it.
pub const CLIPS: usize = 12;
/// One picture, and the edges of the film above and below.
const PICTURE: (f32, f32) = (112.0, 63.0);
pub const BAND: f32 = 11.0;
/// Of the corners of a frame.
const CORNERS: f32 = 3.0;
/// How much larger than its frame a picture is drawn. Its own corners are rounder, as in the list, and
/// have to be outside of the frame, or that would show through beside them.
const OVER: f32 = 1.08;
pub const HEIGHT: f32 = PICTURE.1 + 2.0 * BAND;
/// From one picture to the next. There are nine holes to each.
const PITCH: f32 = PICTURE.0 + 5.0;
/// Points it runs in a second. It is drawn once for each pixel of that and no more often, as a game may
/// be running.
const SPEED: f32 = 14.0;

#[derive(Default)]
pub struct Reel {
    /// How far it has run.
    run: f32,
    last: Option<Instant>,
}

/// Which of `count` pictures are seen in a place `w` wide once the film has run so far to the left,
/// and where each begins, `pitch` after the one before. They come round again after the last.
fn seen(run: f32, w: f32, count: usize, pitch: f32) -> impl Iterator<Item = (usize, f32)> {
    let first = (run / pitch) as usize;
    (first..).map(move |i| (i % count.max(1), i as f32 * pitch - run)).take_while(move |(_, x)| *x < w)
}

impl Reel {
    /// As wide as its place. Without pictures the film is blank. If it is to be boring, there are only
    /// the pictures.
    pub fn show(&mut self, ui: &mut Ui<'_>, pictures: &[Bitmap]) {
        // Pictures go to whole pixels, each to the nearest. So all of the film runs by whole pixels, and
        // is as long in them, or pictures and holes would jump to and fro beside each other.
        let scale = ui.scale_factor();
        let pitch = (PITCH * scale).round() / scale;
        let round = pitch * pictures.len().max(1) as f32;
        if ui.window_focused() && ui.theme().motion > 0.0 {
            let now = Instant::now();
            // After a pause it goes on from where it stood.
            self.run += self.last.replace(now).map_or(0.0, |t| (now - t).as_secs_f32().min(0.1) * SPEED);
            let next = ((self.run * scale).floor() + 1.0) / scale - self.run;
            ui.request_repaint_after(Duration::from_secs_f32(next / SPEED));
        } else {
            self.last = None;
        }
        self.run %= round;
        let run = (self.run * scale).floor() / scale;
        ui.stack().w_fill().h(HEIGHT).overflow_hidden().children(|ui| {
            ui.canvas(Sizing::FILL, Sizing::FILL).pointer_events_none().paint(|p| {
                let (w, h) = p.size();
                let plain = look::boring();
                if !plain {
                    p.rect(Rect::new(0.0, 0.0, w, h), PICKED);
                }
                // Paths, as boxes are fitted to whole pixels and would jump from one to the next.
                let (mut holes, mut blank) = (Path::new(), Path::new());
                let hole = pitch / 9.0;
                let mut x = -(run % hole);
                while x < w && !plain {
                    for y in [BAND / 2.0, h - BAND / 2.0] {
                        holes.rounded_rect(Rect::new(x + hole / 2.0 - 3.0, y - 2.25, 6.0, 4.5), 1.25);
                    }
                    x += hole;
                }
                // Under pictures they would be seen at the edges.
                for (_, x) in seen(run, w, 1, pitch).filter(|_| pictures.is_empty()) {
                    blank.rounded_rect(Rect::new(x, BAND, PICTURE.0, PICTURE.1), CORNERS);
                }
                p.fill_path(&holes, FillRule::NonZero, BLACK);
                p.fill_path(&blank, FillRule::NonZero, if plain { PICKED } else { SURFACE });
            });
            if pictures.is_empty() {
                return;
            }
            let w = ui.window_size().0;
            for (nth, (i, x)) in seen(run, w, pictures.len(), pitch).enumerate() {
                // The film may itself begin between two pixels: never so near to the middle that it could go
                // to either.
                let x = x + 0.1 / scale;
                ui.key(nth, |ui| {
                    let frame = ui.stack().absolute().left(x).top(BAND).size(PICTURE.0, PICTURE.1).rounded(CORNERS).overflow_hidden();
                    frame.children(|ui| {
                        let (w, h) = (PICTURE.0 * OVER, PICTURE.1 * OVER);
                        ui.stack().absolute().left((PICTURE.0 - w) / 2.0).top((PICTURE.1 - h) / 2.0).size(w, h).children(|ui| {
                            ui.image(&pictures[i]).size(w, h).alt(t::clip_frame());
                        });
                    });
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_follow_each_other_and_come_round() {
        let at = |run: f32, count| seen(run, 300.0, count, PITCH).collect::<Vec<_>>();
        assert_eq!(at(0.0, 2), [(0, 0.0), (1, PITCH), (0, 2.0 * PITCH)]);
        assert_eq!(at(PITCH + 10.0, 5), [(1, -10.0), (2, PITCH - 10.0), (3, 2.0 * PITCH - 10.0)]);
        // At the end of a round it is as at the start.
        assert_eq!(at(3.0 * PITCH, 3), at(0.0, 3));
        assert_eq!(at(0.0, 0).len(), 3);
    }

    #[test]
    fn pictures_fill_their_frames_to_the_corners() {
        struct Host(Reel, Bitmap);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(ui, std::slice::from_ref(&self.1));
            }
        }
        // As round as those of the list.
        let (w, h, r) = (128, 72, 14.0f32);
        let outside = |x: usize, w: usize| (r - x as f32 - 0.5).max(x as f32 + 0.5 - w as f32 + r).max(0.0);
        let pixels: Vec<u8> = (0..w * h).flat_map(|i| [255u8, 255, 255, if outside(i % w, w).hypot(outside(i / w, h)) > r { 0 } else { 255 }]).collect();
        let picture = Bitmap::from_rgba(w as u32, h as u32, pixels).unwrap();
        const SCALE: f32 = 2.0;
        let mut target = cpui::Offscreen::new(300.0, HEIGHT, SCALE).unwrap();
        let mut ctx = cpui::Context::new(cpui::Theme { motion: 0.0, ..crate::look::theme() });
        let mut host = Host(Reel::default(), picture);
        for _ in 0..3 {
            ctx.frame(&mut target, &mut host);
        }
        let s = target.snapshot();
        let light = |x: f32, y: f32| s.pixels[(y * SCALE) as usize * s.width as usize + (x * SCALE) as usize].to_le_bytes()[1];
        // Just inside of the round corners of the frame.
        for (x, y) in [(1.5, 1.5), (PICTURE.0 - 2.0, 1.5), (1.5, PICTURE.1 - 2.0), (PICTURE.0 - 2.0, PICTURE.1 - 2.0)] {
            assert!(light(x, BAND + y) > 240, "{x} {y} {}", light(x, BAND + y));
        }
        // And the frame has some.
        assert!(light(0.0, BAND) < 120);
    }

    #[test]
    fn pictures_and_holes_run_as_one() {
        /// Beside something, as on its page, so that it does not begin at a whole pixel.
        struct Host(Reel, Bitmap);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.row().fill().pl(21).children(|ui| self.0.show(ui, std::slice::from_ref(&self.1)));
            }
        }
        let picture = Bitmap::from_rgba(128, 72, vec![255; 128 * 72 * 4]).unwrap();
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let mut target = cpui::Offscreen::new(300.0, HEIGHT, scale).unwrap();
            let mut ctx = cpui::Context::new(cpui::Theme { motion: 0.0, ..crate::look::theme() });
            let mut host = Host(Reel::default(), picture.clone());
            let mut before: Option<Vec<Vec<u32>>> = None;
            for step in 0..40 {
                // A pixel at a time.
                host.0.run = (step as f32 + 0.5) / scale;
                for _ in 0..2 {
                    ctx.frame(&mut target, &mut host);
                }
                let s = target.snapshot();
                let line = |y: f32| {
                    let from = (y * scale) as usize * s.width as usize;
                    s.pixels[from..from + s.width as usize].to_vec()
                };
                let now = vec![line(BAND / 2.0), line(BAND + PICTURE.1 / 2.0)];
                if let Some(before) = &before {
                    // All of it is where it was, but for one pixel.
                    let (from, to) = ((30.0 * scale) as usize, (290.0 * scale) as usize);
                    for (was, is) in before.iter().zip(&now) {
                        let near = |a: &u32, b: &u32| a.to_le_bytes().iter().zip(b.to_le_bytes()).all(|(a, b)| a.abs_diff(b) < 8);
                        assert!(was[from + 1..to + 1].iter().zip(&is[from..to]).all(|(a, b)| near(a, b)), "{scale} {step}");
                    }
                }
                before = Some(now);
            }
        }
    }

    #[test]
    fn it_runs_only_while_the_window_is_in_front() {
        struct Host(Reel);
        impl cpui::App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(ui, &[]);
            }
        }
        let mut target = cpui::Offscreen::new(300.0, HEIGHT, 1.0).unwrap();
        let mut ctx = cpui::Context::new(crate::look::theme());
        let mut host = Host(Reel::default());
        for (front, runs) in [(true, true), (false, false), (true, true)] {
            ctx.set_window_focused(front);
            let was = host.0.run;
            for _ in 0..3 {
                ctx.frame(&mut target, &mut host);
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(host.0.run > was, runs);
        }
    }
}
