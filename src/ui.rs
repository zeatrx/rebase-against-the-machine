use sourceview5::{gtk, prelude::*};
use std::path::Path;

pub fn row(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

pub fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

pub fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class(class);
    label.set_xalign(0.);
    label
}

pub fn flexible(text: &str, class: &str) -> gtk::Label {
    let label = label(text, class);
    label.set_hexpand(true);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label
}

pub fn scroll(widget: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(widget)
        .hexpand(true)
        .vexpand(true)
        .build()
}

pub fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into()
}

pub fn file_icon(path: &Path) -> gtk::Image {
    icon(
        match path.extension().and_then(|s| s.to_str()) {
            Some("py" | "pyi") => "python",
            Some("md" | "rst") => "book",
            Some("json" | "toml" | "yaml" | "yml") => "config",
            Some("csv" | "tsv") => "table",
            _ => "file",
        },
        17,
    )
}

pub fn button(symbol: &str, tip: &str) -> gtk::Button {
    let btn = gtk::Button::builder()
        .child(&icon(symbol, 18))
        .tooltip_text(tip)
        .valign(gtk::Align::Center)
        .build();
    btn.add_css_class("tool");
    btn
}

pub fn action(symbol: &str, tip: &str, action: &str) -> gtk::Button {
    let btn = button(symbol, tip);
    btn.set_action_name(Some(action));
    btn
}

pub fn icon(id: &str, size: i32) -> gtk::Image {
    let art = match id {
        "menu" => r#"<path d="M3 5H21M3 12H21M3 19H21"/>"#,
        "output" => {
            r#"<rect x="2" y="4" width="20" height="16" rx="3"/><path d="M6 9H18M6 14H14"/>"#
        }
        "split" => r#"<rect x="2" y="4" width="20" height="16" rx="2"/><path d="M12 4V20"/>"#,
        "git" => {
            r#"<circle cx="6" cy="5" r="2.5"/><circle cx="6" cy="19" r="2.5"/><circle cx="18" cy="5" r="2.5"/><path d="M6 7.5V16.5M18 7.5Q18 14 6 14"/>"#
        }
        "debug" => {
            r#"<rect x="6" y="6" width="12" height="15" rx="6"/><path d="M8 3L10 6M16 3L14 6M6 10H18M12 10V21M6 10L3 7M6 14H2M6 17L3 20M18 10L21 7M18 14H22M18 17L21 20"/>"#
        }
        "python" => {
            r##"<g stroke="none"><path fill="#68aff3" d="M5 11H2Q0 4 5 4H11V3H6V2Q6 0 12 0T18 3V8Q18 11 15 11H9Q5 11 5 15ZM9 1.4a1 1 0 1 0 .01 2A1 1 0 0 0 9 1.4"/><path fill="#f5ce61" d="M19 9V8Q19 12 15 12H9Q6 12 6 15V21Q6 24 12 24T18 21V20H13V19H19Q24 19 23 10Q23 6 19 6ZM15 20a1 1 0 1 0 .01 2A1 1 0 0 0 15 20"/></g>"##
        }
        "folder" => {
            r##"<path fill="#8796b7" stroke="none" d="M1 5Q1 3 3 3H9L12 6H21Q23 6 23 8V19Q23 21 21 21H3Q1 21 1 19Z"/><path fill="#a2b3d3" stroke="none" d="M1 9H23V19Q23 21 21 21H3Q1 21 1 19Z"/>"##
        }
        "book" => {
            r##"<path stroke="#79b8ff" d="M12 6Q7 3 2 5V19Q7 17 12 20Q17 17 22 19V5Q17 3 12 6V20"/>"##
        }
        "config" => {
            r##"<path stroke="#cc9afb" d="M9 3Q6 3 6 6V9L3 12L6 15V18Q6 21 9 21M15 3Q18 3 18 6V9L21 12L18 15V18Q18 21 15 21"/>"##
        }
        "table" => {
            r##"<g stroke="#70d7b4"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 9H21M9 9V20M3 14H21"/></g>"##
        }
        "file" => r#"<path d="M5 2H14L19 7V22H5ZM14 2V7H19M9 12H15M9 16H13"/>"#,
        "project" => {
            r#"<path d="M2 5Q2 3 4 3H9L12 6H20Q22 6 22 8V18Q22 20 20 20H4Q2 20 2 18ZM2 9H22"/>"#
        }
        "search" => r#"<circle cx="10.5" cy="10.5" r="7.5"/><path d="M16 16L22 22"/>"#,
        "settings" => {
            r#"<path d="M3 6H14M19 6H21M3 12H5M10 12H21M3 18H12M17 18H21"/><circle cx="16.5" cy="6" r="2.5"/><circle cx="7.5" cy="12" r="2.5"/><circle cx="14.5" cy="18" r="2.5"/>"#
        }
        "merge" => {
            r#"<circle cx="6" cy="5" r="2.5"/><circle cx="6" cy="19" r="2.5"/><circle cx="18" cy="15" r="2.5"/><path d="M6 7.5V16.5M6 8Q7 15 15.5 15"/>"#
        }
        "outline" => {
            r#"<rect x="3" y="3" width="7" height="6" rx="1"/><path d="M6 9V18H12"/><rect x="12" y="15" width="9" height="6" rx="1"/>"#
        }
        "console" => {
            r#"<rect x="2" y="4" width="20" height="16" rx="3"/><path d="M6 9L9 12L6 15M12 15H17"/>"#
        }
        "help" => {
            r#"<circle cx="12" cy="12" r="9"/><path d="M9 9C9 5 16 6 15 10Q15 11 12 13V14M12 17V17.2"/>"#
        }
        "check" => r##"<path stroke="#7ed9ad" d="M3 12L9 18L21 5"/>"##,
        "test" => r#"<path d="M8 3H16M10 3V10L4 19Q3 21 6 21H18Q21 21 20 19L14 10V3M8 14H16"/>"#,
        "play" => {
            r##"<path fill="#18372e" stroke="none" d="M5 3Q5 1 7 2L21 11Q22 12 21 13L7 22Q5 23 5 21Z"/>"##
        }
        "stop" => {
            r##"<rect fill="#ff7986" stroke="none" x="4" y="4" width="16" height="16" rx="3"/>"##
        }
        "add" => r#"<path d="M5 12H19M12 5V19"/>"#,
        "save" => r#"<path d="M3 3H17L21 7V21H3ZM7 3V9H16V3M7 21V14H17V21"/>"#,
        "refresh" => {
            r#"<path d="M21 5V11H15M3 19V13H9M21 11A9 9 0 0 0 4 8M3 13A9 9 0 0 0 20 16"/>"#
        }
        "clear" => r#"<path d="M3 6H21M9 6V3H15V6M6 6L7 21H17L18 6M10 10V17M14 10V17"/>"#,
        "close" => r#"<path d="M6 6L18 18M6 18L18 6"/>"#,
        "minus" => r#"<path d="M4 12H20"/>"#,
        "down" => r#"<path d="M6 9L12 15L18 9"/>"#,
        "right" => r#"<path d="M9 6L15 12L9 18"/>"#,
        _ => unreachable!("missing icon: {id}"),
    };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#b3bdcf" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{art}</svg>"##
    );
    let pixbuf = sourceview5::gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(svg)).unwrap();
    let image = gtk::Image::from_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&pixbuf)));
    if !matches!(id, "play" | "stop" | "python" | "folder") {
        image.add_css_class("tint");
    }
    image.set_pixel_size(size);
    image
}
