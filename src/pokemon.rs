use crate::{
    appearance::{Appearance, Mascot},
    ui::*,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sourceview5::{
    gdk_pixbuf::{InterpType, Pixbuf},
    gio, glib, gtk,
    gtk::gdk::Texture,
    prelude::*,
};
use std::{collections::HashMap, rc::Rc, time::Duration};

const CATALOG: &str = "https://pogoapi.net/api/v1/released_pokemon.json";
const ART: &str = "https://raw.githubusercontent.com/PokeAPI/sprites/master/sprites/pokemon/other/official-artwork";

#[derive(Deserialize)]
struct Species {
    id: u16,
    name: String,
}

fn download(url: &str, limit: u64) -> Result<Vec<u8>> {
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(15)))
        .build();
    let mut response = ureq::Agent::new_with_config(config).get(url).call()?;
    Ok(response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()?)
}

fn catalog() -> Result<Vec<Species>> {
    let entries: HashMap<String, Species> =
        serde_json::from_slice(&download(CATALOG, 512 * 1024)?)?;
    let mut species: Vec<_> = entries
        .into_values()
        .filter(|s| {
            s.id > 0
                && !s.name.is_empty()
                && s.name.len() <= 64
                && !s.name.contains(char::is_control)
        })
        .collect();
    ensure!(!species.is_empty(), "No species returned");
    species.sort_unstable_by_key(|s| s.id);
    Ok(species)
}

fn artwork(id: u16, shiny: bool) -> Result<Vec<u8>> {
    let variant = if shiny { "shiny/" } else { "" };
    let bytes = download(&format!("{ART}/{variant}{id}.png"), 2 * 1024 * 1024)?;
    ensure!(
        bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "Expected PNG artwork"
    );
    Ok(bytes)
}

fn decode_art(bytes: Vec<u8>) -> Result<Texture> {
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(bytes));
    let image = Pixbuf::from_stream_at_scale(&stream, 128, 128, false, gio::Cancellable::NONE)?;
    Ok(Texture::for_pixbuf(&image))
}

fn note(text: &str) -> gtk::Label {
    let caption = label(text, "muted");
    caption.set_wrap(true);
    caption.set_max_width_chars(43);
    caption
}

impl Appearance {
    pub fn pokemon_picker(self: &Rc<Self>, parent: &gtk::Window) {
        let picker = gtk::Window::builder()
            .title("Pokémon GO")
            .transient_for(parent)
            .modal(true)
            .destroy_with_parent(true)
            .default_width(390)
            .build();
        picker.set_widget_name("pokemon-picker");
        picker.add_css_class("preferences");
        let body = column(12);
        body.add_css_class("settings-page");
        body.append(&label("Your Pokémon GO favorite", "strong"));
        body.append(&note(
            "Choose a species or bring a photo from your phone. No account connection is needed.",
        ));
        let browse = gtk::Button::with_label("Browse Pokédex");
        browse.add_css_class("apply");
        browse.set_widget_name("browse-dex");
        body.append(&browse);
        let status = note("Online · GO species from PoGoAPI, artwork from PokéAPI.");
        body.append(&status);
        let results = column(6);
        body.append(&results);
        browse.connect_clicked(glib::clone!(
            #[weak]
            picker,
            #[strong]
            status,
            #[strong]
            results,
            #[strong(rename_to = appearance)]
            self,
            move |button| {
                button.set_sensitive(false);
                status.set_text("Loading the Pokémon GO catalog…");
                let button = button.clone();
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    picker,
                    #[strong]
                    appearance,
                    #[strong]
                    status,
                    #[strong]
                    results,
                    async move {
                        let data = gio::spawn_blocking(catalog).await;
                        if !picker.is_visible() {
                            return;
                        }
                        match data {
                            Ok(Ok(species)) => {
                                button.set_visible(false);
                                status.set_text("Choose a result to preview it in Icons.");
                                appearance.show_species(&picker, &results, &status, species);
                            }
                            _ => {
                                status.set_text(
                                    "Couldn’t load the catalog. Retry or use a saved GO Snapshot.",
                                );
                                button.set_sensitive(true);
                            }
                        }
                    }
                ));
            }
        ));
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        body.append(&note("For a specific buddy or costume, save a GO Snapshot or a “What’s Your Favorite?” photo and transfer it here."));
        let photo = gtk::Button::with_label("Open GO Snapshot…");
        photo.add_css_class("flat");
        photo.connect_clicked(glib::clone!(
            #[weak]
            picker,
            #[strong(rename_to = appearance)]
            self,
            move |_| appearance.choose_snapshot(&picker)
        ));
        body.append(&photo);
        if self.prefs.borrow().favorite.is_some() {
            let forget = gtk::Button::with_label("Remove Pokémon favorite");
            forget.add_css_class("flat");
            forget.set_widget_name("forget-favorite");
            forget.connect_clicked(glib::clone!(
                #[weak]
                picker,
                #[weak]
                parent,
                #[strong(rename_to = appearance)]
                self,
                move |_| {
                    appearance.change(|p| {
                        p.favorite = None;
                        p.favorite_name.clear();
                        if p.mascot == Mascot::Favorite {
                            p.mascot = Mascot::Sprout;
                        }
                    });
                    picker.destroy();
                    appearance.fill_dialog(&parent, "icons");
                }
            ));
            body.append(&forget);
        }
        let cancel = gtk::Button::with_label("Cancel");
        cancel.add_css_class("flat");
        cancel.connect_clicked(glib::clone!(
            #[weak]
            picker,
            move |_| picker.close()
        ));
        body.append(&cancel);
        picker.set_child(Some(&body));
        picker.present();
    }

    fn show_species(
        self: &Rc<Self>,
        picker: &gtk::Window,
        panel: &gtk::Box,
        status: &gtk::Label,
        species: Vec<Species>,
    ) {
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Name or Pokédex number")
            .build();
        search.set_widget_name("dex-search");
        let shiny = gtk::CheckButton::with_label("Shiny artwork");
        shiny.set_widget_name("dex-shiny");
        let list = gtk::ListBox::new();
        list.add_css_class("species");
        list.set_selection_mode(gtk::SelectionMode::None);
        list.set_placeholder(Some(&note("No match. Try a species name or number.")));
        for entry in &species {
            let row = gtk::ListBoxRow::new();
            row.set_widget_name(&format!("dex-{}", entry.id));
            let line = row_box(entry);
            row.set_child(Some(&line));
            list.append(&row);
        }
        let results = scroll(&list);
        results.set_min_content_height(166);
        results.set_hscrollbar_policy(gtk::PolicyType::Never);
        panel.append(&search);
        panel.append(&shiny);
        panel.append(&results);
        let species = Rc::new(species);
        search.connect_search_changed(glib::clone!(
            #[strong]
            species,
            #[strong]
            results,
            #[strong]
            list,
            move |search| {
                let query = search.text().trim().trim_start_matches('#').to_lowercase();
                let number = query.parse::<u16>().ok();
                let species = species.clone();
                list.set_filter_func(move |row| {
                    let s = &species[row.index() as usize];
                    Some(s.id) == number || s.name.to_lowercase().contains(&query)
                });
                results.vadjustment().set_value(0.);
            }
        ));
        list.connect_row_activated(glib::clone!(
            #[weak]
            picker,
            #[weak]
            panel,
            #[strong]
            status,
            #[strong(rename_to = appearance)]
            self,
            move |_, row| {
                let entry = &species[row.index() as usize];
                let id = entry.id;
                let variant = shiny.is_active();
                let name = if variant {
                    format!("Shiny {}", entry.name)
                } else {
                    entry.name.clone()
                };
                panel.set_sensitive(false);
                status.set_text(&format!("Loading {name}…"));
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    picker,
                    #[weak]
                    panel,
                    #[strong]
                    status,
                    #[strong]
                    appearance,
                    async move {
                        let art = gio::spawn_blocking(move || artwork(id, variant)).await;
                        if !picker.is_visible() || !panel.is_mapped() {
                            return;
                        }
                        panel.set_sensitive(true);
                        let icon = art
                            .ok()
                            .and_then(Result::ok)
                            .and_then(|b| decode_art(b).ok());
                        if let Some(texture) = icon {
                            appearance.select_pokemon(&picker, name, texture);
                        } else {
                            status
                                .set_text("Artwork unavailable. Retry or choose another variant.");
                        }
                    }
                ));
            }
        ));
        search.grab_focus();
    }

    fn select_pokemon(self: &Rc<Self>, picker: &gtk::Window, name: String, texture: Texture) {
        let Some(parent) = picker.transient_for() else {
            return;
        };
        self.change(|p| {
            p.mascot = Mascot::Favorite;
            p.favorite = Some(texture);
            p.favorite_name = name;
            p.use_custom_icon = false;
        });
        picker.destroy();
        self.fill_dialog(&parent, "icons");
    }

    fn choose_snapshot(self: &Rc<Self>, picker: &gtk::Window) {
        let filter = gtk::FileFilter::new();
        filter.add_mime_type("image/jpeg");
        filter.add_mime_type("image/png");
        filter.set_name(Some("GO photos (JPEG or PNG)"));
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        gtk::FileDialog::builder()
            .title("Open GO Snapshot")
            .filters(&filters)
            .build()
            .open(
                Some(picker),
                gio::Cancellable::NONE,
                glib::clone!(
                    #[weak]
                    picker,
                    #[strong(rename_to = appearance)]
                    self,
                    move |result| {
                        let Ok(file) = result else { return };
                        if let Err(error) = appearance.frame_snapshot(&picker, &file) {
                            gtk::AlertDialog::builder()
                                .message("Could not open snapshot")
                                .detail(error.to_string())
                                .build()
                                .show(Some(&picker));
                        }
                    }
                ),
            );
    }

    pub(crate) fn frame_snapshot(
        self: &Rc<Self>,
        picker: &gtk::Window,
        file: &gio::File,
    ) -> Result<()> {
        let path = file.path().context("Choose a local JPEG or PNG.")?;
        let info = path.metadata()?;
        ensure!(
            info.is_file() && info.len() <= 32 * 1024 * 1024,
            "Choose a photo up to 32 MiB."
        );
        let image = Pixbuf::from_file_at_scale(path, 1600, 1600, true)?;
        let image = image.apply_embedded_orientation().unwrap_or(image);
        let body = column(10);
        body.add_css_class("settings-page");
        body.append(&label("Frame your Pokémon", "strong"));
        let preview = gtk::Image::builder().pixel_size(220).build();
        body.append(&preview);
        let slider = |name, max, initial| {
            let line = row(10);
            let caption = label(name, "muted");
            caption.set_width_chars(10);
            let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0., max, 1.);
            scale.set_hexpand(true);
            scale.set_value(initial);
            caption.set_mnemonic_widget(Some(&scale));
            line.append(&caption);
            line.append(&scale);
            body.append(&line);
            scale
        };
        let x = slider("Horizontal", 100., 50.);
        let y = slider("Vertical", 100., 50.);
        let zoom = slider("Zoom", 400., 0.);
        let crop = glib::clone!(
            #[weak]
            x,
            #[weak]
            y,
            #[weak]
            zoom,
            #[upgrade_or]
            None,
            move || {
                let (w, h) = (image.width(), image.height());
                let side = ((w.min(h) as f64 / (1. + zoom.value() / 100.)).round() as i32).max(1);
                let left = ((w - side) as f64 * x.value() / 100.).round() as i32;
                let top = ((h - side) as f64 * y.value() / 100.).round() as i32;
                Some(image.new_subpixbuf(left, top, side, side))
            }
        );
        let update = glib::clone!(
            #[strong]
            preview,
            #[strong]
            crop,
            move |_: &gtk::Scale| {
                if let Some(area) =
                    crop().and_then(|im| im.scale_simple(220, 220, InterpType::Bilinear))
                {
                    preview.set_paintable(Some(&Texture::for_pixbuf(&area)));
                }
            }
        );
        update(&zoom);
        for scale in [&x, &y, &zoom] {
            scale.connect_value_changed(update.clone());
        }
        let use_icon = gtk::Button::with_label("Use as icon");
        use_icon.set_widget_name("use-snapshot");
        use_icon.add_css_class("apply");
        use_icon.connect_clicked(glib::clone!(
            #[weak]
            picker,
            #[strong(rename_to = appearance)]
            self,
            move |_| {
                if let Some(area) =
                    crop().and_then(|im| im.scale_simple(128, 128, InterpType::Bilinear))
                {
                    appearance.select_pokemon(
                        &picker,
                        "GO Snapshot".into(),
                        Texture::for_pixbuf(&area),
                    );
                }
            }
        ));
        body.append(&use_icon);
        let cancel = gtk::Button::with_label("Cancel");
        cancel.add_css_class("flat");
        cancel.connect_clicked(glib::clone!(
            #[weak]
            picker,
            move |_| picker.close()
        ));
        body.append(&cancel);
        picker.set_child(Some(&body));
        Ok(())
    }
}

fn row_box(entry: &Species) -> gtk::Box {
    let line = row(12);
    line.append(&label(&format!("#{:04}", entry.id), "muted"));
    line.append(&flexible(&entry.name, "species-name"));
    line
}
