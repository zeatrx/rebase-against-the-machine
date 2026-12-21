use crate::{Workbench, appearance::Mascot, feedback::smooth, pixel};
use sourceview5::{
    gdk_pixbuf::Pixbuf,
    glib,
    gtk::{
        self,
        cairo::{self, Context},
    },
    prelude::*,
};
use std::{f64::consts::TAU, rc::Rc, time::Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mood {
    Cheer,
    Oops,
    Wink,
    Love,
    Surprise,
    Dance,
    Nap,
}

impl Workbench {
    pub fn avatar_button(self: &Rc<Self>, image: &gtk::Image) -> gtk::Button {
        let layer = gtk::Overlay::new();
        layer.set_child(Some(image));
        let button = gtk::Button::builder()
            .child(&layer)
            .focus_on_click(false)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .tooltip_text("Say hello to your avatar")
            .build();
        button.add_css_class("avatar");
        button.set_cursor_from_name(Some("pointer"));
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            move |_| {
                const PLAY: [Mood; 5] = [
                    Mood::Wink,
                    Mood::Love,
                    Mood::Surprise,
                    Mood::Dance,
                    Mood::Nap,
                ];
                let index = ide.avatar_click.get();
                ide.avatar_click.set((index + 1) % PLAY.len());
                ide.react(PLAY[index]);
            }
        ));
        button
    }

    pub fn reset_avatar(&self) {
        for image in [&self.logo, &self.empty_logo] {
            if let Some(layer) = image.parent().and_downcast::<gtk::Overlay>()
                && let Some(area) = layer.last_child().and_downcast::<gtk::DrawingArea>()
            {
                layer.remove_overlay(&area);
                image.set_opacity(1.);
            }
        }
    }

    pub fn react(&self, mood: Mood) {
        self.reset_avatar();
        if !self.animations_enabled() {
            return;
        }
        let prefs = self.appearance.prefs.borrow();
        let mascot = prefs.mascot;
        let pixel = prefs.pixel_art;
        let custom = prefs.use_custom_icon;
        let art = if !custom
            && matches!(
                mascot,
                Mascot::Sprout | Mascot::Bloom | Mascot::Snooze | Mascot::Twig
            ) {
            let id = mascot.icon_name();
            if pixel {
                Some(pixel::sprite(id, Some(mood)))
            } else {
                Pixbuf::from_resource(&format!(
                    "/io/rebaseagainstthemachine/Editor/icons/scalable/apps/{id}.svg"
                ))
                .ok()
            }
        } else {
            None
        };
        let start = Instant::now();
        for image in [&self.logo, &self.empty_logo] {
            if !image.is_mapped() {
                continue;
            }
            let Some(layer) = image.parent().and_downcast::<gtk::Overlay>() else {
                continue;
            };
            let area = gtk::DrawingArea::builder()
                .can_target(false)
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            area.set_widget_name(&format!("avatar-{mood:?}"));
            let art = if custom {
                // Use the displayed import so pixel previews keep their exact grid.
                image
                    .paintable()
                    .and_downcast::<gtk::gdk::Texture>()
                    .and_then(|texture| gtk::gdk::pixbuf_get_from_texture(&texture))
            } else {
                art.clone()
            };
            if art.is_some() {
                image.set_opacity(0.);
            }
            let progress = move || start.elapsed().as_secs_f64() / 0.84;
            area.set_draw_func(move |_, cr, w, h| {
                let t = progress().min(1.);
                cr.scale(w as f64 / 128., h as f64 / 128.);
                if let Some(sprite) = &art {
                    let _ = cr.save();
                    let paint = || {
                        let _ = cr.save();
                        let scale = 128. / f64::from(sprite.width());
                        cr.scale(scale, scale);
                        cr.set_source_pixbuf(sprite, 0., 0.);
                        if pixel {
                            cr.source().set_filter(cairo::Filter::Nearest);
                        }
                        let _ = cr.paint();
                        let _ = cr.restore();
                    };
                    if mascot == Mascot::Twig && !custom {
                        swing(cr, mood, t, pixel.then_some(w), paint);
                    } else {
                        pose(cr, mood, t, pixel.then_some(w));
                        paint();
                    }
                    if !pixel && !custom {
                        cr.push_group();
                        face(cr, mascot, mood);
                        let _ = cr.pop_group_to_source();
                        let _ = cr.paint_with_alpha(smooth(t * 12.) * smooth((1. - t) * 7.));
                    }
                    let _ = cr.restore();
                }
                charms(cr, mood, t);
            });
            crate::feedback::animate(&layer, &area, progress, Some(image));
        }
    }
}

fn snap(d: f64, width: i32) -> f64 {
    (d * f64::from(width) / 128.).round() * 128. / f64::from(width)
}

fn swing(cr: &Context, mood: Mood, t: f64, pixel_width: Option<i32>, paint: impl Fn()) {
    let pulse = smooth(t * 4.) * smooth((1. - t) * 2.5);
    let beat = (t * TAU * 2.).sin() * pulse;
    let hop = smooth((t - 0.08) * 5.) * smooth((0.58 - t) * 4.);
    let (sway, lift) = match mood {
        Mood::Cheer => (0.13 * beat, 0.16 * hop),
        Mood::Oops => (
            0.16 * (t * TAU * 3.).sin() * (1. - t).powi(2),
            -0.03 * pulse,
        ),
        Mood::Wink => (0.16 * pulse, 0.04 * pulse),
        Mood::Love => (0.12 * beat, 0.07 * beat * beat),
        Mood::Surprise => (0., 0.19 * hop),
        Mood::Dance => (0.21 * beat, 0.08 * beat * beat),
        Mood::Nap => (-0.08 * pulse, -0.05 * pulse),
    };
    // Both avatar sizes (32 and 64) meet this cut on a whole pixel.
    const GRIP: f64 = 36.;
    let band = |top, bottom| {
        cr.rectangle(0., top, 128., bottom - top);
        cr.clip();
    };
    let _ = cr.save();
    band(0., GRIP);
    paint();
    let _ = cr.restore();

    let bend = |bottom, shear, stretch| {
        band(GRIP, bottom);
        cr.translate(0., GRIP);
        cr.transform(cairo::Matrix::new(1., 0., shear, stretch, 0., 0.));
        cr.translate(0., -GRIP);
    };
    if let Some(w) = pixel_width {
        // Stretch only the arms so the pixel face moves as a single piece.
        const SHOULDERS: f64 = 52.;
        let dx = snap((44. * sway).max(-5.5), w);
        let dy = snap(-44. * lift, w);
        let span = SHOULDERS - GRIP;
        let _ = cr.save();
        bend(SHOULDERS + dy, dx / span, 1. + dy / span);
        paint();
        let _ = cr.restore();
        band(SHOULDERS + dy, 128.);
        cr.translate(dx, dy);
    } else {
        bend(128., sway, 1. - lift);
    }
    paint();
}

fn pose(cr: &Context, mood: Mood, t: f64, pixel_width: Option<i32>) {
    let pulse = smooth(t * 4.) * smooth((1. - t) * 2.5);
    let beat = (t * TAU * 2.).sin() * pulse;
    let hop = smooth((t - 0.08) * 5.) * smooth((0.58 - t) * 4.);
    let (x, y, tilt) = match mood {
        Mood::Cheer => (
            0.,
            4. * (t * TAU * 2.).sin() * (1. - t) - 9. * hop,
            -0.1 * hop,
        ),
        Mood::Oops => (
            9. * (t * TAU * 3.).sin() * (1. - t).powi(2),
            4. * pulse,
            -0.09 * pulse,
        ),
        Mood::Wink => (-4. * pulse, 2. * beat, -0.21 * pulse),
        Mood::Love => (0., -5. * beat * beat, 0.12 * beat),
        Mood::Surprise => (0., -8. * hop, 0.),
        Mood::Dance => (6. * beat, -5. * beat * beat, 0.28 * beat),
        Mood::Nap => (3. * pulse, 5. * pulse, 0.25 * pulse),
    };
    if let Some(w) = pixel_width {
        // Keep sprite edges on whole pixels instead of resampling a rotation.
        cr.translate(snap(x, w), snap(y, w));
        return;
    }
    let squash = if matches!(mood, Mood::Cheer | Mood::Surprise) {
        0.09 * (smooth(t * 12.) - smooth((t - 0.09) * 9.)) - 0.04 * hop
    } else {
        0.
    };
    cr.translate(64. + x, 64. + y + squash * 42.);
    cr.rotate(tilt);
    cr.scale(
        1. - pulse * 0.08 + squash * 0.35,
        1. - pulse * 0.08 - squash,
    );
    cr.translate(-64., -64.);
}

fn circle(cr: &Context, x: f64, y: f64, radius: f64) {
    cr.arc(x, y, radius, 0., TAU);
    let _ = cr.fill();
}

fn face(cr: &Context, mascot: Mascot, mood: Mood) {
    if mascot == Mascot::Twig {
        // Match the head group in ratm-twig.svg.
        cr.translate(46., 83.);
        cr.rotate(-12_f64.to_radians());
        cr.scale(0.64, 0.64);
        cr.translate(-64., -66.);
    }
    let mask = match mascot {
        Mascot::Bloom => (0.61, 0.31, 0.36),
        Mascot::Snooze => (0.35, 0.35, 0.49),
        _ => (0.53, 0.32, 0.24),
    };
    let ink = || cr.set_source_rgb(0.16, 0.09, 0.15);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_width(7.);
    for x in [39., 89.] {
        let y = if mascot == Mascot::Snooze { 69. } else { 66. };
        cr.set_source_rgb(mask.0, mask.1, mask.2);
        circle(cr, x, y, 13.);
        ink();
        match mood {
            Mood::Oops => {
                for d in [-7., 7.] {
                    cr.move_to(x - 7., y - d);
                    cr.line_to(x + 7., y + d);
                }
                let _ = cr.stroke();
            }
            Mood::Love => {
                cr.set_source_rgb(1., 0.35, 0.53);
                cr.move_to(x, y + 11.);
                cr.curve_to(x - 25., y - 6., x - 7., y - 18., x, y - 6.);
                cr.curve_to(x + 7., y - 18., x + 25., y - 6., x, y + 11.);
                let _ = cr.fill();
            }
            Mood::Surprise | Mood::Wink if mood == Mood::Surprise || x < 64. => {
                cr.set_source_rgb(1., 1., 1.);
                circle(cr, x, y, 11.);
                ink();
                circle(cr, x, y, 6.);
                cr.set_source_rgb(1., 1., 1.);
                circle(cr, x - 2., y - 2., 2.5);
            }
            _ => {
                let slope = if mood == Mood::Nap { 1. } else { -1. };
                cr.move_to(x - 9., y - 3. * slope);
                cr.curve_to(
                    x - 4.,
                    y + 7. * slope,
                    x + 4.,
                    y + 7. * slope,
                    x + 9.,
                    y - 3. * slope,
                );
                let _ = cr.stroke();
            }
        }
    }
    match mascot {
        Mascot::Bloom | Mascot::Snooze => cr.set_source_rgb(1., 0.95, 0.86),
        Mascot::Twig => cr.set_source_rgb(1., 0.945, 0.824),
        _ => cr.set_source_rgb(1., 0.89, 0.70),
    }
    cr.rectangle(47., 83., 34., 19.);
    let _ = cr.fill();
    ink();
    cr.set_line_width(6.);
    match mood {
        Mood::Surprise | Mood::Nap => circle(cr, 64., 93., 7.),
        Mood::Oops => {
            cr.move_to(52., 97.);
            cr.curve_to(58., 87., 70., 87., 76., 97.);
            let _ = cr.stroke();
        }
        _ => {
            cr.move_to(49., 86.);
            cr.curve_to(51., 108., 77., 108., 79., 86.);
            let _ = cr.fill();
            cr.set_source_rgb(1., 0.5, 0.57);
            circle(cr, 64., 98., 4.);
        }
    }
}

// Two staggered accents frame any artwork, including imported images. Draw
// the silhouettes directly so small symbols don't depend on a fallback font.
fn charms(cr: &Context, mood: Mood, t: f64) {
    for (side, delay, size) in [(1., 0., 1.), (-1., 0.16, 0.74)] {
        let u = ((t - delay) / 0.84).clamp(0., 1.);
        let pop = smooth(u * 5.) * smooth((1. - u) * 3.);
        if pop == 0. {
            continue;
        }
        let beat = (u * TAU).sin();
        let (x, y, tilt) = match mood {
            Mood::Cheer => (41. + 5. * beat, 47. - 33. * u, 1.2 * (u - 0.4)),
            Mood::Oops => (
                43. + 4. * (u * TAU * 3.).sin() * (1. - u),
                23. + 19. * u,
                0.2,
            ),
            Mood::Wink => (44. - 8. * beat, 32. - 9. * beat, u * 1.6),
            Mood::Love => (41. + 4. * beat, 49. - 39. * u, 0.25 * beat),
            Mood::Surprise => (38. + 7. * pop, 43. - 17. * pop, 0.32),
            Mood::Dance => (
                40. + 4. * beat,
                37. + 9. * (u * TAU * 2.).cos(),
                0.42 * beat,
            ),
            Mood::Nap => (35. + 9. * u, 45. - 31. * u, -0.24 * beat),
        };
        let _ = cr.save();
        cr.translate(64. + side * x, y);
        cr.rotate(side * tilt);
        let scale = size * pop * (1. + 0.09 * beat);
        cr.scale(scale, scale);
        charm(cr, mood);
        let _ = cr.restore();
    }
}

fn charm(cr: &Context, mood: Mood) {
    let color = match mood {
        Mood::Cheer | Mood::Wink => {
            let star = mood == Mood::Cheer;
            let points = if star { 10 } else { 8 };
            for i in 0..points {
                let angle = TAU * f64::from(i) / f64::from(points);
                let radius = if i % 2 == 0 { 17. } else { 7. };
                cr.line_to(radius * angle.sin(), -radius * angle.cos());
            }
            if star {
                (1., 0.84, 0.29)
            } else {
                (0.46, 1., 0.77)
            }
        }
        Mood::Love => {
            cr.move_to(0., 15.);
            cr.curve_to(-31., -5., -10., -23., 0., -10.);
            cr.curve_to(10., -23., 31., -5., 0., 15.);
            (1., 0.44, 0.64)
        }
        Mood::Dance => {
            cr.move_to(-1., 8.);
            cr.line_to(-1., -15.);
            cr.line_to(14., -11.);
            cr.line_to(14., -3.);
            cr.line_to(6., -6.);
            cr.line_to(6., 8.);
            cr.curve_to(6., 17., -13., 21., -13., 10.);
            cr.curve_to(-13., 4., -6., 1., -1., 3.);
            (0.81, 0.66, 1.)
        }
        Mood::Nap => {
            for (x, y) in [
                (-12., -13.),
                (12., -13.),
                (12., -7.),
                (-3., 6.),
                (12., 6.),
                (12., 13.),
                (-12., 13.),
                (-12., 7.),
                (3., -6.),
                (-12., -6.),
            ] {
                cr.line_to(x, y);
            }
            (0.68, 0.83, 1.)
        }
        Mood::Oops | Mood::Surprise => {
            cr.arc(0., 12., 4.5, 0., TAU);
            cr.close_path();
            cr.move_to(-4., 3.);
            cr.line_to(-6., -15.);
            cr.line_to(6., -15.);
            cr.line_to(4., 3.);
            if mood == Mood::Oops {
                (1., 0.43, 0.47)
            } else {
                (0.52, 0.89, 1.)
            }
        }
    };
    cr.close_path();
    cr.set_line_join(cairo::LineJoin::Round);
    cr.set_source_rgba(0.12, 0.1, 0.19, 0.93);
    cr.set_line_width(7.);
    let _ = cr.stroke_preserve();
    cr.set_source_rgb(color.0, color.1, color.2);
    let _ = cr.fill();
}
