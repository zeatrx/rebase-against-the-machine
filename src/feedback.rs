use crate::{Workbench, mascot::Mood};
use sourceview5::{
    glib,
    gtk::{self, cairo},
    prelude::*,
};
use std::{
    f64::consts::TAU,
    time::{Duration, Instant},
};

impl Workbench {
    pub fn status_feedback(&self, success: bool) {
        show(self, &self.status_icon, None, success);
    }

    pub fn animations_enabled(&self) -> bool {
        let settings = self.overlay.settings();
        // Newer GTK versions expose reduced motion separately from animations.
        let reduced = "gtk-interface-reduced-motion";
        self.appearance.prefs.borrow().event_animations
            && settings.is_gtk_enable_animations()
            && !(settings.has_property(reduced)
                && glib::EnumValue::from_value(&settings.property_value(reduced))
                    .is_some_and(|(_, value)| value.nick() == "reduce"))
    }
}

// Only one result at a time, including when a second run starts immediately.
pub fn clear(anchor: &impl IsA<gtk::Widget>) {
    if let Some(layer) = anchor
        .ancestor(gtk::Overlay::static_type())
        .and_downcast::<gtk::Overlay>()
        && let Some(previous) = layer
            .last_child()
            .filter(|w| w.has_css_class("event-badge"))
    {
        layer.remove_overlay(&previous);
    }
}

pub fn show(
    ide: &Workbench,
    anchor: &impl IsA<gtk::Widget>,
    center: Option<(i32, i32)>,
    success: bool,
) {
    if !ide.animations_enabled() {
        return;
    }
    ide.react(if success { Mood::Cheer } else { Mood::Oops });
    // The console can be hidden or still waiting for its first allocation.
    let anchor = if anchor.is_mapped() && anchor.width() > 0 {
        anchor.as_ref()
    } else {
        ide.status_icon.upcast_ref()
    };
    clear(anchor);
    let Some(layer) = anchor
        .ancestor(gtk::Overlay::static_type())
        .and_downcast::<gtk::Overlay>()
    else {
        return;
    };
    if !anchor.is_mapped() {
        return;
    }
    let (x, y) = if let Some(center) = center {
        center
    } else {
        let Some(bounds) = anchor.compute_bounds(&layer) else {
            return;
        };
        // Non-merge results walk the perimeter by at most two pixels per axis.
        let offsets = [(0, -2), (2, -1), (2, 1), (0, 2), (-2, 1), (-2, -1)];
        let step = if glib::random_int_range(0, 2) == 0 {
            1
        } else {
            offsets.len() - 1
        };
        let index = (ide.badge_position.get() + step) % offsets.len();
        ide.badge_position.set(index);
        let (dx, dy) = offsets[index];
        (
            (bounds.x() + bounds.width() * 0.5).round() as i32 + dx,
            (bounds.y() + bounds.height() * 0.5).round() as i32 + dy,
        )
    };
    let left = (x - 32).max(0);
    let top = (y - 32).max(0);
    let badge = gtk::DrawingArea::builder()
        .content_width(64)
        .content_height(64)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Start)
        .margin_start(left)
        .margin_top(top)
        .can_target(false)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    badge.add_css_class("event-badge");
    badge.set_widget_name(if success {
        "feedback-check"
    } else {
        "feedback-error"
    });
    let start = Instant::now();
    let progress = move || start.elapsed().as_secs_f64() / 0.54;
    badge.set_draw_func(move |_, cr, _, _| {
        let t = progress().min(1.);
        cr.translate((x - left).into(), (y - top).into());
        draw(cr, t, success);
    });
    animate(&layer, &badge, progress, None);
}

// Replacing an effect drops its drawing area. A cancelled animation must
// never restore the image over a newer expression.
pub fn animate(
    layer: &gtk::Overlay,
    area: &gtk::DrawingArea,
    progress: impl Fn() -> f64 + 'static,
    avatar: Option<&gtk::Image>,
) {
    layer.add_overlay(area);
    let area = area.downgrade();
    let avatar = avatar.map(|image| image.downgrade());
    glib::timeout_add_local(Duration::from_millis(16), move || {
        let Some(area) = area.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let Some(layer) = area.parent().and_downcast::<gtk::Overlay>() else {
            return glib::ControlFlow::Break;
        };
        let t = progress();
        if t >= 1. || !layer.is_mapped() || !layer.settings().is_gtk_enable_animations() {
            if let Some(image) = avatar.as_ref().and_then(glib::WeakRef::upgrade) {
                image.set_opacity(1.);
            }
            layer.remove_overlay(&area);
            return glib::ControlFlow::Break;
        }
        if avatar.is_none() {
            area.set_opacity(smooth((1. - t) * 3.));
        }
        area.queue_draw();
        glib::ControlFlow::Continue
    });
}

pub fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn draw(cr: &cairo::Context, t: f64, success: bool) {
    let (r, g, b) = if success {
        (0.45, 0.93, 0.71)
    } else {
        (1., 0.47, 0.51)
    };
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);

    // Let the ripple stay at the impact point while the mark lifts or shakes.
    let burst = 1. - (1. - t * 1.4).max(0.).powi(3);
    cr.set_source_rgba(r, g, b, 0.65 * (1. - burst));
    cr.arc(0., 0., 10. + 13. * burst, 0., TAU);
    cr.set_line_width(1.6);
    let _ = cr.stroke();
    cr.set_source_rgba(r, g, b, 1. - smooth((t - 0.26) * 2.));
    cr.set_line_width(2.);
    for angle in [0.07, 0.35, 0.55, 0.72, 0.9] {
        let (sin, cos) = (angle * TAU).sin_cos();
        let distance = 10. + 16. * burst;
        let tail = distance - 5. * smooth(t * 6.) * (1. - t);
        cr.move_to(cos * tail, sin * tail);
        cr.line_to(cos * distance, sin * distance);
    }
    let _ = cr.stroke();
    if success {
        cr.translate(0., -9. * smooth((t - 0.25) / 0.75));
    } else {
        cr.translate((t * TAU * 3.).sin() * 4. * (1. - t).powi(2), 0.);
    }
    let scale = 0.48 + 0.64 * smooth(t * 6.) - 0.12 * smooth((t - 0.17) * 4.);
    cr.scale(scale, scale);
    cr.set_source_rgba(0.08, 0.09, 0.15, 0.32);
    cr.arc(0., 1., 12., 0., TAU);
    let _ = cr.fill();
    cr.set_source_rgb(r, g, b);
    cr.arc(0., 0., 11., 0., TAU);
    let _ = cr.fill();
    cr.set_source_rgb(0.12, 0.13, 0.18);
    cr.set_line_width(2.6);
    if success {
        cr.set_dash(&[16. * smooth(t * 4.), 20.], 0.);
        cr.move_to(-5., 0.);
        cr.line_to(-1.5, 3.5);
        cr.line_to(5., -4.);
    } else {
        cr.move_to(-4., -4.);
        cr.line_to(4., 4.);
        cr.move_to(-4., 4.);
        cr.line_to(4., -4.);
    }
    let _ = cr.stroke();
}
