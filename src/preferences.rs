use crate::{
    Workbench,
    appearance::{Appearance, Mascot, Palette, Preferences, Theme, Wrap},
    ui::*,
};
use sourceview5::{self as source, gio, glib, gtk, prelude::*};
use std::rc::Rc;

impl Workbench {
    pub fn zoom(&self, delta: i32) {
        self.appearance.change(|p| {
            p.size = if delta == 0 {
                Preferences::default().size
            } else {
                (p.size + delta).clamp(10, 32)
            };
        });
        if let Err(error) = self.appearance.save() {
            self.message("Could not save preferences", &error.to_string());
        }
    }

    pub fn preferences(self: &Rc<Self>) {
        let dialog = gtk::Window::builder()
            .title("Appearance & layout")
            .transient_for(&self.window.upgrade().unwrap())
            .modal(true)
            .destroy_with_parent(true)
            .default_width(480)
            .default_height(680)
            .build();
        dialog.add_css_class("preferences");
        let appearance = &self.appearance;
        let original = appearance.prefs.borrow().clone();
        dialog.connect_close_request(glib::clone!(
            #[strong]
            appearance,
            move |_| {
                appearance.change(|p| *p = original.clone());
                glib::Propagation::Proceed
            }
        ));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            dialog,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gtk::gdk::Key::Escape {
                    dialog.close();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        dialog.add_controller(keys);
        appearance.fill_dialog(&dialog, "appearance");
        dialog.present();
    }
}

fn group() -> gtk::Box {
    let panel = column(0);
    panel.add_css_class("settings-group");
    panel
}

fn setting(group: &gtk::Box, title: &str, control: &impl IsA<gtk::Widget>) {
    let line = row(10);
    line.add_css_class("settings-row");
    let caption = flexible(title, "setting");
    control.set_widget_name(&title.to_lowercase().replace(' ', "-"));
    caption.set_mnemonic_widget(Some(control));
    line.append(&caption);
    control.set_valign(gtk::Align::Center);
    line.append(control);
    group.append(&line);
}

fn draw_preview(area: &gtk::DrawingArea, colors: Palette) {
    area.set_content_height(64);
    area.set_draw_func(move |_, cr, w, h| {
        use std::f64::consts::{FRAC_PI_2, TAU};
        let w = f64::from(w);
        let h = f64::from(h);
        let ink = |color: &str, alpha| {
            let rgb = gtk::gdk::RGBA::parse(color).unwrap();
            cr.set_source_rgba(
                rgb.red().into(),
                rgb.green().into(),
                rgb.blue().into(),
                alpha,
            );
        };
        let rect = |x, y, width, height, color: &str| {
            ink(color, 1.);
            cr.rectangle(x, y, width, height);
            let _ = cr.fill();
        };
        // Keep the entire frame inside the drawing area, even at fractional scale.
        for (x, y, quarter) in [
            (w - 7., 7., -1.),
            (w - 7., h - 7., 0.),
            (7., h - 7., 1.),
            (7., 7., 2.),
        ] {
            cr.arc(x, y, 5., quarter * FRAC_PI_2, (quarter + 1.) * FRAC_PI_2);
        }
        cr.close_path();
        ink(colors.muted, 0.68);
        cr.set_line_width(2.);
        let _ = cr.stroke_preserve();
        cr.clip();
        rect(0., 0., w, h, colors.background);
        let sidebar = (w * 0.24).round();
        rect(0., 0., w, 15., colors.header);
        rect(0., 15., sidebar, h - 15., colors.surface);
        ink(colors.muted, 0.8);
        for x in [9., 15., 21.] {
            cr.arc(x, 8.5, 1.7, 0., TAU);
            let _ = cr.fill();
        }
        ink(colors.muted, 0.35);
        cr.rectangle(0., 14., w, 1.);
        cr.rectangle(sidebar - 1., 15., 1., h - 15.);
        for y in [23., 31., 39.] {
            cr.rectangle(8., y, sidebar - 14., 2.);
        }
        let _ = cr.fill();
        rect(sidebar, 13., (w * 0.3).round(), 2., colors.accent);
        for (x, y, length, color) in [
            (0.30, 23., 0.12, colors.keyword),
            (0.45, 23., 0.32, colors.function),
            (0.37, 32., 0.42, colors.string),
            (0.37, 41., 0.21, colors.keyword),
            (0.61, 41., 0.26, colors.text),
            (0.30, 51., 0.26, colors.function),
        ] {
            rect((x * w).round(), y, (w * length).round(), 3., color);
        }
    });
}

impl Appearance {
    fn toggle(
        self: &Rc<Self>,
        group: &gtk::Box,
        name: &str,
        field: fn(&mut Preferences) -> &mut bool,
    ) {
        let switch = gtk::Switch::new();
        switch.set_active(*field(&mut self.prefs.borrow_mut()));
        switch.connect_active_notify(glib::clone!(
            #[strong(rename_to = appearance)]
            self,
            move |switch| {
                appearance.change(|prefs| *field(prefs) = switch.is_active());
            }
        ));
        setting(group, name, &switch);
    }

    fn choices<T: Copy + PartialEq + 'static>(
        self: &Rc<Self>,
        prefix: &str,
        options: &[(T, &str)],
        selected: T,
        preview: impl Fn(T) -> gtk::Widget,
        select: fn(&mut Preferences, T),
    ) -> gtk::Grid {
        let grid = gtk::Grid::builder()
            .column_homogeneous(true)
            .row_homogeneous(true)
            .margin_top(5)
            .column_spacing(8)
            .row_spacing(10)
            .build();
        let mut first = None;
        for (index, &(value, name)) in options.iter().enumerate() {
            let card = gtk::ToggleButton::new();
            card.set_widget_name(&format!(
                "{prefix}-{}",
                name.to_lowercase().replace(' ', "-")
            ));
            card.add_css_class("choice-card");
            card.set_group(first.as_ref());
            first.get_or_insert_with(|| card.clone());
            let body = column(3);
            body.append(&preview(value));
            let caption = gtk::Label::builder()
                .label(name)
                .justify(gtk::Justification::Center)
                .wrap(true)
                .hexpand(true)
                .build();
            body.append(&caption);
            card.set_child(Some(&body));
            card.set_tooltip_text(Some(name));
            card.set_active(selected == value);
            card.connect_toggled(glib::clone!(
                #[strong(rename_to = appearance)]
                self,
                move |card| {
                    if card.is_active() {
                        appearance.change(|p| select(p, value));
                    }
                }
            ));
            grid.attach(&card, index as i32 % 3, index as i32 / 3, 1, 1);
        }
        grid
    }

    fn icon_page(self: &Rc<Self>, dialog: &gtk::Window) -> gtk::Box {
        let page = column(10);
        page.add_css_class("settings-page");
        let style = row(8);
        style.set_homogeneous(true);
        let classic = gtk::ToggleButton::new();
        let pixel = gtk::ToggleButton::new();
        pixel.set_group(Some(&classic));
        for (button, name, is_pixel) in [(&classic, "Classic", false), (&pixel, "Pixel Art", true)]
        {
            let content = row(8);
            content.set_halign(gtk::Align::Center);
            let image = if is_pixel {
                gtk::Image::from_paintable(Some(&crate::pixel::mascot(crate::APP_ID, None, 26)))
            } else {
                gtk::Image::from_icon_name(crate::APP_ID)
            };
            image.set_pixel_size(26);
            content.append(&image);
            content.append(&label(name, "strong"));
            button.set_child(Some(&content));
            button.set_widget_name(if is_pixel { "pixel-art" } else { "classic" });
            button.add_css_class("choice-card");
            button.set_active(self.prefs.borrow().pixel_art == is_pixel);
            style.append(button);
        }
        pixel.connect_toggled(glib::clone!(
            #[strong(rename_to = appearance)]
            self,
            move |button| appearance.change(|p| p.pixel_art = button.is_active())
        ));
        page.append(&label("Avatar style", "settings-heading"));
        page.append(&style);
        let motion = group();
        self.toggle(&motion, "Event animations", |p| &mut p.event_animations);
        motion.set_tooltip_text(Some(
            "Reactions to runs, merge choices and avatar clicks. Follows the desktop animation setting.",
        ));
        page.append(&motion);
        page.append(&label("Choose your avatar", "settings-heading"));
        let preview = |name: &'static str, texture: Option<&gtk::gdk::Texture>, size| {
            let image = gtk::Image::new();
            image.set_pixel_size(size);
            let original = texture.cloned();
            let sprite = crate::pixel::mascot(name, texture, size);
            let update = glib::clone!(
                #[weak]
                image,
                move |button: &gtk::ToggleButton| {
                    if button.is_active() {
                        image.set_paintable(Some(&sprite));
                    } else if let Some(texture) = &original {
                        image.set_paintable(Some(texture));
                    } else {
                        image.set_icon_name(Some(name));
                    }
                }
            );
            update(&pixel);
            pixel.connect_toggled(update);
            image
        };
        let prefs = self.prefs.borrow();
        let mut options = Mascot::BUILT_INS.to_vec();
        if prefs.favorite.is_some() {
            options.push((Mascot::Favorite, &prefs.favorite_name));
        }
        let grid = self.choices(
            "mascot",
            &options,
            prefs.mascot,
            |mascot| {
                let favorite = prefs
                    .favorite
                    .as_ref()
                    .filter(|_| mascot == Mascot::Favorite);
                preview(mascot.icon_name(), favorite, 88).upcast()
            },
            |prefs, mascot| {
                prefs.mascot = mascot;
                prefs.use_custom_icon = false;
            },
        );
        page.append(&grid);
        let actions = row(8);
        let go = gtk::Button::new();
        go.set_widget_name("pokemon-go");
        go.set_tooltip_text(Some("Browse Pokémon GO species or crop a GO Snapshot"));
        if let Some(favorite) = grid.child_at(2, 1) {
            favorite.set_widget_name("mascot-favorite");
            go.set_label("Pokémon GO…");
            go.add_css_class("flat");
            actions.append(&go);
        } else {
            let body = column(3);
            let ball = gtk::Image::from_icon_name("ratm-dex");
            ball.set_pixel_size(88);
            body.append(&ball);
            body.append(&gtk::Label::new(Some("Pokémon GO…")));
            go.add_css_class("choice-card");
            go.set_child(Some(&body));
            grid.attach(&go, 2, 1, 1, 1);
        }
        go.connect_clicked(glib::clone!(
            #[strong(rename_to = appearance)]
            self,
            #[weak]
            dialog,
            move |_| appearance.pokemon_picker(&dialog)
        ));
        if let Some(texture) = &prefs.custom_icon {
            let custom = gtk::ToggleButton::new();
            custom.set_widget_name("custom-icon");
            custom.add_css_class("choice-card");
            custom.set_group(
                grid.child_at(0, 0)
                    .and_downcast::<gtk::ToggleButton>()
                    .as_ref(),
            );
            let body = row(10);
            body.append(&preview("custom", Some(texture), 44));
            body.append(&flexible("Custom icon", "strong"));
            custom.set_child(Some(&body));
            custom.set_active(prefs.use_custom_icon);
            custom.connect_toggled(glib::clone!(
                #[strong(rename_to = appearance)]
                self,
                move |button| {
                    if button.is_active() {
                        appearance.change(|p| p.use_custom_icon = true);
                    }
                }
            ));
            page.append(&custom);
            let remove = gtk::Button::with_label("Remove custom");
            remove.set_widget_name("remove-icon");
            remove.add_css_class("flat");
            remove.connect_clicked(glib::clone!(
                #[strong(rename_to = appearance)]
                self,
                #[weak]
                dialog,
                move |_| {
                    appearance.change(|p| {
                        p.custom_icon = None;
                        p.use_custom_icon = false;
                    });
                    appearance.fill_dialog(&dialog, "icons");
                }
            ));
            actions.append(&remove);
        }
        actions.append(&flexible("", "spacer"));
        let import = gtk::Button::with_label("Import icon…");
        import.add_css_class("apply");
        import.connect_clicked(glib::clone!(
            #[strong(rename_to = appearance)]
            self,
            #[weak]
            dialog,
            move |_| appearance.choose_icon(&dialog)
        ));
        actions.append(&import);
        page.append(&actions);
        let hint = label(
            "Click your avatar in the title bar or empty editor for a surprise.",
            "muted",
        );
        hint.set_wrap(true);
        page.append(&hint);
        page
    }

    fn choose_icon(self: &Rc<Self>, dialog: &gtk::Window) {
        let images = gtk::FileFilter::new();
        images.set_name(Some("Images"));
        images.add_pixbuf_formats();
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&images);
        let chooser = gtk::FileDialog::builder()
            .title("Import icon")
            .filters(&filters)
            .default_filter(&images)
            .build();
        chooser.open(
            Some(dialog),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = appearance)]
                self,
                #[weak]
                dialog,
                move |result| {
                    let result = match result {
                        Ok(file) => appearance.import_icon(&dialog, &file),
                        Err(error) if error.matches(gtk::DialogError::Dismissed) => return,
                        Err(error) => Err(error.into()),
                    };
                    if let Err(error) = result {
                        gtk::AlertDialog::builder()
                            .message("Could not import icon")
                            .detail(error.to_string())
                            .build()
                            .show(Some(&dialog));
                    }
                }
            ),
        );
    }

    pub fn import_icon(
        self: &Rc<Self>,
        dialog: &gtk::Window,
        file: &gio::File,
    ) -> anyhow::Result<()> {
        let path = file
            .path()
            .ok_or_else(|| anyhow::anyhow!("Choose a local image."))?;
        let metadata = std::fs::metadata(&path)?;
        anyhow::ensure!(
            metadata.is_file() && metadata.len() <= 8 * 1024 * 1024,
            "Choose an image up to 8 MiB."
        );
        use source::gdk_pixbuf::{Colorspace, Pixbuf};
        const SIZE: i32 = 128;
        let image = Pixbuf::from_file_at_scale(path, SIZE, SIZE, true)?;
        let image = image.apply_embedded_orientation().unwrap_or(image);
        // Window icons must be square. Center wide or tall artwork without cropping it.
        let square = Pixbuf::new(Colorspace::Rgb, true, 8, SIZE, SIZE)
            .ok_or_else(|| anyhow::anyhow!("Could not allocate icon image."))?;
        square.fill(0);
        let (w, h) = (image.width(), image.height());
        image.copy_area(0, 0, w, h, &square, (SIZE - w) / 2, (SIZE - h) / 2);
        self.change(|p| {
            p.custom_icon = Some(gtk::gdk::Texture::for_pixbuf(&square));
            p.use_custom_icon = true;
        });
        self.fill_dialog(dialog, "icons");
        Ok(())
    }

    fn theme_page(self: &Rc<Self>) -> gtk::Box {
        let prefs = self.prefs.borrow().clone();
        let page = column(10);
        page.add_css_class("settings-page");
        page.append(&label("Color theme", "settings-heading"));
        page.append(&self.choices(
            "theme",
            &Theme::ALL,
            prefs.theme,
            |theme| {
                let mini = gtk::DrawingArea::new();
                draw_preview(&mini, self.colors(theme));
                mini.upcast()
            },
            |prefs, theme| prefs.theme = theme,
        ));
        let choices = [
            "Theme default",
            "Orange",
            "Blue",
            "Teal",
            "Green",
            "Yellow",
            "Red",
            "Pink",
            "Purple",
            "Slate",
        ];
        let accent = gtk::DropDown::from_strings(&choices);
        accent.set_selected(
            choices
                .iter()
                .position(|name| name.eq_ignore_ascii_case(&prefs.accent))
                .unwrap_or(0) as u32,
        );
        accent.connect_selected_notify(glib::clone!(
            #[strong(rename_to = appearance)]
            self,
            move |menu| {
                let Some(name) = choices.get(menu.selected() as usize) else {
                    return;
                };
                let value = if menu.selected() == 0 {
                    String::new()
                } else {
                    name.to_lowercase()
                };
                appearance.change(|p| p.accent = value);
            }
        ));
        setting(&page, "Accent color", &accent);
        page.append(&label("Workspace", "settings-heading"));
        let layout = group();
        self.toggle(&layout, "Compact spacing", |p| &mut p.compact);
        self.toggle(&layout, "Sidebar on the right", |p| &mut p.sidebar_right);
        self.toggle(&layout, "File breadcrumbs", |p| &mut p.breadcrumbs);
        self.toggle(&layout, "Status bar", |p| &mut p.status_bar);
        page.append(&layout);
        page
    }

    fn editor_page(self: &Rc<Self>) -> gtk::Box {
        let prefs = self.prefs.borrow().clone();
        let page = column(10);
        page.add_css_class("settings-page");
        page.append(&label("Preview", "settings-heading"));
        let buffer = source::Buffer::new(None);
        buffer.set_language(
            source::LanguageManager::default()
                .language("python3")
                .as_ref(),
        );
        buffer.set_text(
            "def greet(name: str) -> str:\n\treturn f\"Hello, {name}!\"\n\nprint(greet('world'))",
        );
        let preview = source::View::with_buffer(&buffer);
        preview.set_left_margin(10);
        preview.set_top_margin(8);
        preview.set_bottom_margin(8);
        preview.set_monospace(true);
        preview.set_cursor_visible(false);
        self.style_view(&preview);
        let preview_box = scroll(&preview);
        preview_box.set_min_content_height(136);
        preview_box.set_vexpand(false);
        page.append(&preview_box);

        page.append(&label("Typography", "settings-heading"));
        let typography = group();
        let mut fonts = page
            .pango_context()
            .list_families()
            .into_iter()
            .filter(|family| family.is_monospace())
            .map(|family| family.name().to_string())
            .collect::<Vec<_>>();
        fonts.sort();
        fonts.insert(0, "System monospace".to_owned());
        let font =
            gtk::DropDown::from_strings(&fonts.iter().map(String::as_str).collect::<Vec<_>>());
        font.set_enable_search(true);
        font.set_selected(
            fonts
                .iter()
                .position(|name| name == &prefs.font)
                .unwrap_or(0) as u32,
        );
        font.connect_selected_notify(glib::clone!(
            #[strong(rename_to = appearance)]
            self,
            move |menu| {
                let index = menu.selected() as usize;
                if let Some(name) = fonts.get(index) {
                    appearance.change(|p| {
                        p.font = if index == 0 {
                            String::new()
                        } else {
                            name.clone()
                        }
                    });
                }
            }
        ));
        setting(&typography, "Editor font", &font);
        let size = gtk::SpinButton::with_range(10., 32., 1.);
        size.set_value(prefs.size.into());
        size.connect_value_changed(glib::clone!(
            #[strong(rename_to = appearance)]
            self,
            move |size| {
                appearance.change(|p| p.size = size.value_as_int());
            }
        ));
        setting(&typography, "Text size (px)", &size);
        page.append(&typography);
        page.append(&label("Keyboard & indentation", "settings-heading"));
        let keyboard = group();
        self.toggle(&keyboard, "Insert spaces instead of tabs", |p| {
            &mut p.insert_spaces
        });
        let width = gtk::SpinButton::with_range(1., 16., 1.);
        width.set_value(prefs.tab_width.into());
        width.connect_value_changed(glib::clone!(
            #[strong(rename_to = appearance)]
            self,
            move |spin| appearance.change(|p| p.tab_width = spin.value_as_int() as u32)
        ));
        setting(&keyboard, "Tab width (columns)", &width);
        self.toggle(&keyboard, "Vim bindings", |p| &mut p.vim);
        page.append(&keyboard);
        let hint = label(
            "Vim: press i to insert, Esc for Normal mode, :w to save.",
            "muted",
        );
        hint.set_wrap(true);
        page.append(&hint);
        page.append(&label("Reading & editing", "settings-heading"));
        let editing = group();
        let wrap = gtk::DropDown::from_strings(&["Narrow windows", "Always", "Never"]);
        wrap.set_selected(prefs.wrap as u32);
        wrap.connect_selected_notify(glib::clone!(
            #[strong(rename_to = appearance)]
            self,
            move |menu| {
                appearance.change(|p| {
                    p.wrap = match menu.selected() {
                        1 => Wrap::Always,
                        2 => Wrap::Never,
                        _ => Wrap::Auto,
                    }
                });
            }
        ));
        setting(&editing, "Wrap long lines", &wrap);
        self.toggle(&editing, "Line numbers", |p| &mut p.numbers);
        self.toggle(&editing, "Highlight current line", |p| &mut p.highlight);
        self.toggle(&editing, "Column guide at 88", |p| &mut p.guide);
        page.append(&editing);
        page
    }

    pub(crate) fn fill_dialog(self: &Rc<Self>, dialog: &gtk::Window, tab: &str) {
        let body = column(0);
        let pages = gtk::Stack::new();
        pages.set_widget_name("settings-pages");
        for (page, name, title) in [
            (self.theme_page(), "appearance", "Appearance"),
            (self.editor_page(), "editor", "Editor"),
            (self.icon_page(dialog), "icons", "Icons"),
        ] {
            let pane = scroll(&page);
            pane.set_hscrollbar_policy(gtk::PolicyType::Never);
            pages.add_titled(&pane, Some(name), title);
        }
        pages.set_visible_child_name(tab);
        let tabs = gtk::StackSwitcher::builder()
            .stack(&pages)
            .halign(gtk::Align::Center)
            .build();
        tabs.add_css_class("settings-tabs");
        body.append(&tabs);
        body.append(&pages);
        let buttons = row(8);
        buttons.add_css_class("settings-actions");
        let reset = gtk::Button::with_label("Reset defaults");
        reset.add_css_class("flat");
        reset.connect_clicked(glib::clone!(
            #[strong(rename_to = appearance)]
            self,
            #[weak]
            dialog,
            move |_| {
                appearance.change(|p| *p = Preferences::default());
                appearance.fill_dialog(&dialog, "appearance");
            }
        ));
        buttons.append(&reset);
        buttons.append(&flexible("", "spacer"));
        let cancel = gtk::Button::with_label("Cancel");
        cancel.add_css_class("flat");
        cancel.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| dialog.close()
        ));
        buttons.append(&cancel);
        let apply = gtk::Button::with_label("Apply");
        apply.set_widget_name("apply-settings");
        apply.add_css_class("apply");
        apply.connect_clicked(glib::clone!(
            #[strong(rename_to = appearance)]
            self,
            #[weak]
            dialog,
            move |_| {
                match appearance.save() {
                    Ok(()) => dialog.destroy(),
                    Err(error) => gtk::AlertDialog::builder()
                        .message("Could not save preferences")
                        .detail(error.to_string())
                        .build()
                        .show(Some(&dialog)),
                }
            }
        ));
        buttons.append(&apply);
        body.append(&buttons);
        dialog.set_child(Some(&body));
    }
}
