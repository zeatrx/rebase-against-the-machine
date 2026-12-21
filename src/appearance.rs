use crate::Workbench;
use serde::{Deserialize, Serialize};
use sourceview5::{self as source, gio, glib, gtk, prelude::*};
use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    UbuntuLight,
    UbuntuDark,
    Midnight,
    Nord,
    Paper,
}

impl Theme {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::System, "Follow GNOME"),
        (Self::UbuntuLight, "Ubuntu Light"),
        (Self::UbuntuDark, "Ubuntu Dark"),
        (Self::Midnight, "Midnight"),
        (Self::Nord, "Nord"),
        (Self::Paper, "Paper"),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mascot {
    #[default]
    #[serde(alias = "pixel", alias = "byte", alias = "captain")]
    Sprout,
    Bloom,
    Snooze,
    Twig,
    Pikachu,
    Eevee,
    Favorite,
}

impl Mascot {
    pub const BUILT_INS: [(Self, &'static str); 6] = [
        (Self::Sprout, "Sprout"),
        (Self::Bloom, "Bloom"),
        (Self::Snooze, "Snooze"),
        (Self::Twig, "Twig"),
        (Self::Pikachu, "Pikachu"),
        (Self::Eevee, "Eevee"),
    ];

    pub fn icon_name(self) -> &'static str {
        match self {
            Self::Sprout | Self::Favorite => crate::APP_ID,
            Self::Bloom => "ratm-bloom",
            Self::Snooze => "ratm-snooze",
            Self::Twig => "ratm-twig",
            Self::Pikachu => "ratm-pikachu",
            Self::Eevee => "ratm-eevee",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wrap {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackageManager {
    #[default]
    Pip,
    Uv,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub theme: Theme,
    #[serde(alias = "sloth")]
    pub mascot: Mascot,
    pub pixel_art: bool,
    pub event_animations: bool,
    #[serde(with = "icon_png", skip_serializing_if = "Option::is_none")]
    pub favorite: Option<gtk::gdk::Texture>,
    pub favorite_name: String,
    #[serde(with = "icon_png", skip_serializing_if = "Option::is_none")]
    pub custom_icon: Option<gtk::gdk::Texture>,
    pub use_custom_icon: bool,
    pub accent: String,
    pub font: String,
    pub size: i32,
    pub tab_width: u32,
    pub insert_spaces: bool,
    pub vim: bool,
    pub package_manager: PackageManager,
    pub compact: bool,
    pub sidebar_right: bool,
    pub breadcrumbs: bool,
    pub status_bar: bool,
    pub numbers: bool,
    pub highlight: bool,
    pub guide: bool,
    pub wrap: Wrap,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            mascot: Mascot::default(),
            pixel_art: false,
            event_animations: true,
            favorite: None,
            favorite_name: String::new(),
            custom_icon: None,
            use_custom_icon: false,
            accent: String::new(),
            font: String::new(),
            size: 15,
            tab_width: 4,
            insert_spaces: true,
            vim: false,
            package_manager: PackageManager::Pip,
            compact: false,
            sidebar_right: false,
            breadcrumbs: true,
            status_bar: true,
            numbers: true,
            highlight: true,
            guide: false,
            wrap: Wrap::Auto,
        }
    }
}

// Keep the small PNG in the same atomic save as its selection. A cancelled
// preview never overwrites the previously imported image.
mod icon_png {
    use serde::{Deserialize, Deserializer, Serializer};
    use sourceview5::{glib, gtk::gdk::Texture, prelude::*};

    pub fn serialize<S: Serializer>(
        icon: &Option<Texture>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match icon {
            Some(icon) => serializer.serialize_str(&glib::base64_encode(&icon.save_to_png_bytes())),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Texture>, D::Error> {
        let data = Option::<String>::deserialize(deserializer)?;
        Ok(data.and_then(|data| {
            let bytes = glib::Bytes::from_owned(glib::base64_decode(&data));
            Texture::from_bytes(&bytes).ok()
        }))
    }
}

impl Preferences {
    pub fn active_icon(&self) -> Option<&gtk::gdk::Texture> {
        if self.use_custom_icon {
            self.custom_icon.as_ref()
        } else if self.mascot == Mascot::Favorite {
            self.favorite.as_ref()
        } else {
            None
        }
    }

    pub fn load(path: &Path) -> Self {
        let mut prefs: Self = fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        prefs.size = prefs.size.clamp(10, 32);
        prefs.tab_width = prefs.tab_width.clamp(1, 16);
        if prefs.favorite.is_none() && prefs.mascot == Mascot::Favorite {
            prefs.mascot = Mascot::Sprout;
        }
        prefs.use_custom_icon &= prefs.custom_icon.is_some();
        prefs
    }

    fn save(&self, path: &Path) -> anyhow::Result<()> {
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub background: &'static str,
    pub surface: &'static str,
    pub header: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub accent: &'static str,
    pub keyword: &'static str,
    pub function: &'static str,
    pub string: &'static str,
}

impl Palette {
    fn preset(theme: Theme) -> Self {
        use Theme::*;
        match theme {
            UbuntuLight => Self {
                dark: false,
                background: "#ffffff",
                surface: "#f6f5f4",
                header: "#ebe9e8",
                text: "#29262c",
                muted: "#625d65",
                accent: "#d04410",
                keyword: "#77216f",
                function: "#185ca3",
                string: "#34702a",
            },
            UbuntuDark => Self {
                dark: true,
                background: "#222125",
                surface: "#2c2b2f",
                header: "#363439",
                text: "#f3f1f0",
                muted: "#c0bbc4",
                accent: "#ff8049",
                keyword: "#df9ed9",
                function: "#86c3ff",
                string: "#a6db95",
            },
            Nord => Self {
                dark: true,
                background: "#2e3440",
                surface: "#353d4c",
                header: "#3b4252",
                text: "#eceff4",
                muted: "#b2bfd2",
                accent: "#88c0d0",
                keyword: "#b48ead",
                function: "#8fcbef",
                string: "#a3be8c",
            },
            Paper => Self {
                dark: false,
                background: "#fffbf0",
                surface: "#f5efdf",
                header: "#ede5d0",
                text: "#40372e",
                muted: "#746650",
                accent: "#98601c",
                keyword: "#974354",
                function: "#225687",
                string: "#496521",
            },
            Midnight => Self {
                dark: true,
                background: "#171a22",
                surface: "#1e222d",
                header: "#212530",
                text: "#d6deed",
                muted: "#a0acc2",
                accent: "#87a7ff",
                keyword: "#c29afb",
                function: "#80baff",
                string: "#a1d9a1",
            },
            System => unreachable!("resolve desktop preferences before choosing a palette"),
        }
    }

    fn with_accent(mut self, name: &str) -> Self {
        let colors = match name {
            "blue" => ("#1c63bd", "#7bb5ff"),
            "teal" | "viridian" | "prussiangreen" => ("#00796c", "#55d9c2"),
            "green" | "sage" | "olive" => ("#387720", "#8bd078"),
            "yellow" | "gold" => ("#916000", "#f7ca55"),
            "orange" => ("#d04410", "#ff8049"),
            "red" => ("#ba232e", "#ff838a"),
            "pink" | "magenta" => ("#b62d73", "#ff94c8"),
            "purple" => ("#803fb1", "#d0a1ff"),
            "slate" | "bark" => ("#556575", "#b2c1d3"),
            _ => return self,
        };
        self.accent = if self.dark { colors.1 } else { colors.0 };
        self
    }

    // Both GTK and GtkSourceView consume the same color roles.
    fn render(&self, template: &str) -> String {
        let tone = |dark, light| if self.dark { dark } else { light };
        let mut text = template.to_owned();
        for (role, color) in [
            ("$background", self.background),
            ("$surface", self.surface),
            ("$header", self.header),
            ("$text", self.text),
            ("$muted", self.muted),
            ("$accent", self.accent),
            ("$keyword", self.keyword),
            ("$function", self.function),
            ("$string", self.string),
            ("$number", tone("#f6af81", "#93410d")),
            ("$type", tone("#6bdacc", "#006b72")),
            ("$operator", tone("#ec9db7", "#972e5c")),
            ("$danger", tone("#ff9aa8", "#ae2735")),
            ("$border", tone("#13151d", "#d3d0cc")),
            ("$contrast", tone("#171a22", "#ffffff")),
            ("$hover", tone("rgba(255,255,255,0.09)", "rgba(0,0,0,0.07)")),
            ("$filter", tone("none", "brightness(0.48)")),
        ] {
            text = text.replace(role, color);
        }
        text
    }

    fn scheme(&self) -> Option<source::StyleScheme> {
        let manager = source::StyleSchemeManager::new();
        let dir = tempfile::tempdir().ok()?;
        fs::write(
            dir.path().join("workbench.xml"),
            self.render(include_str!("workbench.xml")),
        )
        .ok()?;
        manager.prepend_search_path(dir.path().to_str()?);
        manager
            .scheme("workbench")
            .or_else(|| manager.scheme(if self.dark { "Adwaita-dark" } else { "Adwaita" }))
    }
}

pub fn gnome_settings(backend: Option<&gio::SettingsBackend>) -> Option<gio::Settings> {
    let schema =
        gio::SettingsSchemaSource::default()?.lookup("org.gnome.desktop.interface", true)?;
    Some(gio::Settings::new_full(&schema, backend, None))
}

#[test]
fn migrate_previous_icons() {
    for (name, expected) in [
        ("sprout", Mascot::Sprout),
        ("bloom", Mascot::Bloom),
        ("snooze", Mascot::Snooze),
        ("byte", Mascot::Sprout),
        ("pixel", Mascot::Sprout),
        ("captain", Mascot::Sprout),
    ] {
        let old = serde_json::json!({"sloth": name, "theme": "nord", "size": 21});
        let prefs: Preferences = serde_json::from_value(old).unwrap();
        assert_eq!(
            (prefs.mascot, prefs.theme, prefs.size),
            (expected, Theme::Nord, 21)
        );
    }
}

pub struct Appearance {
    pub prefs: RefCell<Preferences>,
    path: PathBuf,
    desktop: Option<gio::Settings>,
    pub css: gtk::CssProvider,
    palette: RefCell<Option<Palette>>,
    scheme: RefCell<Option<source::StyleScheme>>,
    windows: RefCell<Vec<Weak<Workbench>>>,
    views: RefCell<Vec<glib::WeakRef<source::View>>>,
}

impl Appearance {
    pub fn history_dir(&self) -> PathBuf {
        self.path.with_file_name("history")
    }

    pub fn new(path: PathBuf, desktop: Option<gio::Settings>) -> Rc<Self> {
        let this = Rc::new(Self {
            prefs: RefCell::new(Preferences::load(&path)),
            path,
            desktop,
            css: gtk::CssProvider::new(),
            palette: RefCell::default(),
            scheme: RefCell::default(),
            windows: RefCell::default(),
            views: RefCell::default(),
        });
        gtk::style_context_add_provider_for_display(
            &gtk::gdk::Display::default().unwrap(),
            &this.css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        if let Some(desktop) = &this.desktop {
            desktop.connect_changed(
                None,
                glib::clone!(
                    #[weak]
                    this,
                    move |_, key| {
                        if matches!(
                            key,
                            "gtk-theme" | "color-scheme" | "accent-color" | "monospace-font-name"
                        ) {
                            this.refresh();
                        }
                    }
                ),
            );
        }
        if let Some(settings) = gtk::Settings::default() {
            settings.connect_gtk_theme_name_notify(glib::clone!(
                #[weak]
                this,
                move |_| this.refresh()
            ));
        }
        this.refresh();
        this
    }

    fn desktop_value(&self, key: &str) -> String {
        self.desktop
            .as_ref()
            .filter(|s| {
                s.settings_schema()
                    .is_some_and(|schema| schema.has_key(key))
            })
            .map(|s| s.string(key).to_string())
            .unwrap_or_default()
    }

    pub fn colors(&self, theme: Theme) -> Palette {
        if theme != Theme::System {
            return Palette::preset(theme);
        }
        let mut name = self.desktop_value("gtk-theme").to_lowercase();
        if name.is_empty() {
            name = gtk::Settings::default()
                .and_then(|s| s.gtk_theme_name())
                .unwrap_or_default()
                .to_lowercase();
        }
        let dark = match self.desktop_value("color-scheme").as_str() {
            "prefer-dark" => true,
            "prefer-light" => false,
            _ => {
                name.contains("dark")
                    || gtk::Settings::default()
                        .is_some_and(|s| s.is_gtk_application_prefer_dark_theme())
            }
        };
        let yaru = name.starts_with("yaru");
        let preset = match (dark, yaru) {
            (true, true) => Theme::UbuntuDark,
            (true, false) => Theme::Midnight,
            (false, _) => Theme::UbuntuLight,
        };
        let gnome_accent = self.desktop_value("accent-color");
        let variant = name
            .split('-')
            .nth(1)
            .filter(|s| !matches!(*s, "dark" | "light"));
        let accent = if yaru
            && (gnome_accent.is_empty()
                || self
                    .desktop
                    .as_ref()
                    .is_some_and(|s| s.user_value("accent-color").is_none()))
        {
            variant.unwrap_or("orange")
        } else {
            &gnome_accent
        };
        Palette::preset(preset).with_accent(accent)
    }

    pub fn register(&self, window: &Rc<Workbench>) {
        self.windows.borrow_mut().push(Rc::downgrade(window));
        window.apply_layout(&self.prefs.borrow());
    }

    pub fn style_view(&self, view: &source::View) {
        self.update_view(view);
        self.views.borrow_mut().push(view.downgrade());
    }

    fn update_view(&self, view: &source::View) {
        let prefs = self.prefs.borrow();
        if let Ok(buffer) = view.buffer().downcast::<source::Buffer>() {
            buffer.set_style_scheme(self.scheme.borrow().as_ref());
        }
        view.set_show_line_numbers(prefs.numbers);
        view.set_tab_width(prefs.tab_width);
        view.set_insert_spaces_instead_of_tabs(prefs.insert_spaces);
        view.set_highlight_current_line(prefs.highlight && view.is_editable());
        view.set_show_right_margin(prefs.guide);
        view.set_right_margin_position(88);
        view.set_pixels_above_lines(if prefs.compact { 0 } else { 2 });
        view.set_pixels_below_lines(if prefs.compact { 1 } else { 2 });
        self.wrap_view(view, view.has_css_class("narrow"));
    }

    pub fn wrap_view(&self, view: &source::View, narrow: bool) {
        if narrow {
            view.add_css_class("narrow");
        } else {
            view.remove_css_class("narrow");
        }
        let wrap = match self.prefs.borrow().wrap {
            Wrap::Always => true,
            Wrap::Never => false,
            Wrap::Auto => narrow,
        };
        view.set_wrap_mode(if wrap {
            gtk::WrapMode::WordChar
        } else {
            gtk::WrapMode::None
        });
    }

    pub fn change(&self, change: impl FnOnce(&mut Preferences)) {
        change(&mut self.prefs.borrow_mut());
        self.refresh();
    }

    pub fn save(&self) -> anyhow::Result<()> {
        self.prefs.borrow().save(&self.path)
    }

    fn refresh(&self) {
        let prefs = self.prefs.borrow();
        let palette = self.colors(prefs.theme).with_accent(&prefs.accent);
        if self.palette.replace(Some(palette)) != Some(palette) {
            self.scheme.replace(palette.scheme());
        }
        let mut font = prefs.font.clone();
        if font.is_empty() {
            let system = self.desktop_value("monospace-font-name");
            font = gtk::pango::FontDescription::from_string(&system)
                .family()
                .unwrap_or_default()
                .to_string();
        }
        let font = if font.is_empty()
            || font
                .chars()
                .any(|c| c.is_control() || matches!(c, '"' | '\\'))
        {
            "monospace".into()
        } else {
            format!("\"{font}\", monospace")
        };
        let css = palette
            .render(include_str!("style.css"))
            .replace("$size", &format!("{}px", prefs.size))
            .replace("$small", &format!("{}px", (prefs.size - 1).max(10)))
            .replace("$font", &font);
        self.css.load_from_data(&css);
        self.views.borrow_mut().retain(|weak| {
            let Some(view) = weak.upgrade() else {
                return false;
            };
            self.update_view(&view);
            true
        });
        self.windows.borrow_mut().retain(|weak| {
            let Some(window) = weak.upgrade() else {
                return false;
            };
            window.apply_layout(&prefs);
            true
        });
    }
}
