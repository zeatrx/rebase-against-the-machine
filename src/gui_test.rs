use super::*;
use appearance::{Mascot, Theme, Wrap};
use std::{fs, time::Duration};

// Each Rust test gets a different thread, but GTK only allows one per process.
pub fn isolated_gtk_test() -> bool {
    const CHILD: &str = "RATM_GUI_TEST_CHILD";
    if env::var_os(CHILD).is_some() {
        return true;
    }
    let result = std::process::Command::new(env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            std::thread::current().name().unwrap(),
        ])
        .env(CHILD, "1")
        .status()
        .unwrap();
    assert!(result.success());
    false
}

#[test]
#[ignore = "requires a graphical session and python3"]
fn edit_save_and_run() {
    gtk::init().unwrap();
    let app = application();
    app.register(gio::Cancellable::NONE).unwrap();
    let icons = gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap());
    assert!(icons.has_icon(APP_ID));
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("settings/appearance.json");
    let desktop = appearance::gnome_settings(Some(&gio::memory_settings_backend_new()));
    let appearance = Appearance::new(config.clone(), desktop.clone());
    let errors = Rc::new(RefCell::new(Vec::new()));
    appearance.css.connect_parsing_error(glib::clone!(
        #[strong]
        errors,
        move |_, _, error| {
            errors.borrow_mut().push(error.to_string());
        }
    ));
    let root = temp.path().join("stargazer");
    for path in [
        "main.py",
        "orbit/__init__.py",
        "orbit/catalog.py",
        "orbit/models.py",
        "data/planets.csv",
        "README.md",
        "tests/test_orbit.py",
    ] {
        let target = root.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(Path::new("examples/stargazer").join(path), target).unwrap();
    }
    let projects = ProjectWindow::attach(&app);
    let ide = projects.start(&app, &root, appearance.clone());
    let window = ide.window.upgrade().unwrap();
    let context = glib::MainContext::default();
    let main = ide.active().unwrap();
    assert!(main.buffer.language().is_some());
    main.buffer
        .insert(&mut main.buffer.end_iter(), "\nprint('✓ done')\n");
    assert!(main.dirty());
    let before = main.text();
    if let Some(desktop) = &desktop {
        let schema = desktop.settings_schema().unwrap();
        desktop.set_string("gtk-theme", "Yaru-dark").unwrap();
        if schema.has_key("color-scheme") {
            desktop.set_string("color-scheme", "prefer-dark").unwrap();
        }
        let dark = main.buffer.style_scheme().unwrap();
        assert!(appearance.colors(Theme::System).dark);
        desktop.set_string("gtk-theme", "Yaru").unwrap();
        if schema.has_key("color-scheme") {
            desktop.set_string("color-scheme", "default").unwrap();
        }
        wait_until(&context, || {
            main.buffer.style_scheme().as_ref() != Some(&dark)
        });
        assert!(!appearance.colors(Theme::System).dark);
        if schema.has_key("accent-color") {
            desktop.set_string("accent-color", "teal").unwrap();
            assert_eq!(appearance.colors(Theme::System).accent, "#00796c");
        }
        // Build the Follow GNOME card with the same dark surfaces as Midnight.
        desktop.set_string("gtk-theme", "Adwaita-dark").unwrap();
    }

    window.lookup_action("preferences").unwrap().activate(None);
    let dialog = gtk::Window::list_toplevels()
        .into_iter()
        .find(|w| w.has_css_class("preferences"))
        .unwrap()
        .downcast::<gtk::Window>()
        .unwrap();
    let find = |name: &str| find_control(dialog.upcast_ref(), name).unwrap();
    find("theme-ubuntu-light")
        .downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    assert_eq!(appearance.prefs.borrow().theme, Theme::UbuntuLight);
    context.block_on(glib::timeout_future(Duration::from_millis(180)));
    capture(&dialog, "target/preferences.png");
    find("theme-midnight")
        .downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    context.block_on(glib::timeout_future(Duration::from_millis(180)));
    capture(&dialog, "target/midnight.png");
    capture_scaled(&dialog, "target/midnight-125.png", 1.25);
    for (_, name) in Theme::ALL {
        check_caption(&find(&format!(
            "theme-{}",
            name.to_lowercase().replace(' ', "-")
        )));
    }
    let pages = find("settings-pages").downcast::<gtk::Stack>().unwrap();
    pages.set_visible_child_name("icons");
    for (mascot, name) in Mascot::BUILT_INS {
        assert!(icons.has_icon(mascot.icon_name()));
        find(&format!("mascot-{}", name.to_lowercase()))
            .downcast::<gtk::ToggleButton>()
            .unwrap()
            .set_active(true);
        assert_eq!(ide.logo.icon_name().as_deref(), Some(mascot.icon_name()));
        assert_eq!(
            ide.empty_logo.icon_name().as_deref(),
            Some(mascot.icon_name())
        );
        assert_eq!(window.icon_name().as_deref(), Some(mascot.icon_name()));
    }
    context.block_on(glib::timeout_future(Duration::from_millis(180)));
    capture(&dialog, "target/icons.png");
    let toolbar_icon = ide
        .sidebar
        .project
        .child()
        .and_downcast::<gtk::Image>()
        .unwrap();
    let classic = toolbar_icon.paintable().unwrap();
    let pixel = find("pixel-art").downcast::<gtk::ToggleButton>().unwrap();
    pixel.set_active(true);
    assert!(ide.logo.paintable().is_some() && ide.empty_logo.paintable().is_some());
    assert_eq!(toolbar_icon.paintable().unwrap(), classic);
    context.block_on(glib::timeout_future(Duration::from_millis(180)));
    capture(&dialog, "target/pixel-icons.png");
    capture(window.upcast_ref(), "target/pixel-workbench.png");
    find("classic")
        .downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    assert_eq!(
        ide.logo.icon_name().as_deref(),
        Some(Mascot::Eevee.icon_name())
    );
    for (_, name) in Mascot::BUILT_INS {
        check_caption(&find(&format!("mascot-{}", name.to_lowercase())));
    }
    let file = gio::File::for_path(temp.path().join("custom.svg"));
    let path = file.path().unwrap();
    fs::write(&path, "not an image").unwrap();
    assert!(appearance.import_icon(&dialog, &file).is_err());
    assert_eq!(
        ide.logo.icon_name().as_deref(),
        Some(Mascot::Eevee.icon_name())
    );
    fs::write(
        &path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200">
        <rect width="300" height="200" rx="40" fill="#087E85"/>
        <path d="M25 168L102 52L162 134L208 85L275 168Z" fill="#fff"/></svg>"##,
    )
    .unwrap();
    appearance.import_icon(&dialog, &file).unwrap();
    let custom = ide.logo.paintable().unwrap();
    find("pixel-art")
        .downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    assert_ne!(custom, ide.logo.paintable().unwrap());
    find("classic")
        .downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    assert_eq!(Some(custom), ide.logo.paintable());
    assert!(ide.logo.paintable().is_some());
    assert_eq!(ide.logo.paintable(), ide.empty_logo.paintable());
    let original = ide.logo.paintable();
    let settings = window.settings();
    let animations = settings.is_gtk_enable_animations();
    settings.set_gtk_enable_animations(true);
    ide.react(mascot::Mood::Dance);
    assert_eq!(ide.logo.opacity(), 0.);
    ide.reset_avatar();
    assert_eq!(ide.logo.opacity(), 1.);
    assert_eq!(ide.logo.paintable(), original);
    find("remove-icon")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    assert_eq!(
        ide.logo.icon_name().as_deref(),
        Some(Mascot::Eevee.icon_name())
    );
    appearance.import_icon(&dialog, &file).unwrap();
    if env::var_os("RATM_LIVE_POKEDEX").is_some() {
        let picker = open_picker(&dialog);
        let control = |name| find_control(picker.upcast_ref(), name);
        control("browse-dex")
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        wait_until(&context, || control("dex-search").is_some());
        let search = control("dex-search")
            .unwrap()
            .downcast::<gtk::SearchEntry>()
            .unwrap();
        search.set_text("vulpix");
        wait_until(&context, || !control("dex-1").unwrap().is_child_visible());
        assert!(control("dex-37").unwrap().is_child_visible());
        control("dex-shiny")
            .unwrap()
            .downcast::<gtk::CheckButton>()
            .unwrap()
            .set_active(true);
        context.block_on(glib::timeout_future(Duration::from_millis(180)));
        capture(&picker, "target/pokedex.png");
        search.set_text("#0133");
        wait_until(&context, || control("dex-133").unwrap().is_child_visible());
        control("dex-133")
            .unwrap()
            .downcast::<gtk::ListBoxRow>()
            .unwrap()
            .emit_activate();
        wait_until(&context, || {
            appearance.prefs.borrow().mascot == Mascot::Favorite
        });
        assert_eq!(appearance.prefs.borrow().favorite_name, "Shiny Eevee");
        context.block_on(glib::timeout_future(Duration::from_millis(180)));
        capture(&dialog, "target/favorite.png");
    }
    find("pixel-art")
        .downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    dialog.close();
    assert_eq!(*appearance.prefs.borrow(), Preferences::default());
    assert_eq!(
        ide.logo.icon_name().as_deref(),
        Some(Mascot::Twig.icon_name())
    );
    assert!(!config.exists());

    window.lookup_action("preferences").unwrap().activate(None);
    let dialog = gtk::Window::list_toplevels()
        .into_iter()
        .find(|w| w.is_visible() && w.has_css_class("preferences"))
        .unwrap()
        .downcast::<gtk::Window>()
        .unwrap();
    let find = |name: &str| find_control(dialog.upcast_ref(), name).unwrap();
    find("theme-paper")
        .downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    find("sidebar-on-the-right")
        .downcast::<gtk::Switch>()
        .unwrap()
        .set_active(true);
    find("line-numbers")
        .downcast::<gtk::Switch>()
        .unwrap()
        .set_active(false);
    find("status-bar")
        .downcast::<gtk::Switch>()
        .unwrap()
        .set_active(false);
    find("compact-spacing")
        .downcast::<gtk::Switch>()
        .unwrap()
        .set_active(true);
    let pages = find("settings-pages").downcast::<gtk::Stack>().unwrap();
    pages.set_visible_child_name("icons");
    appearance.import_icon(&dialog, &file).unwrap();
    let picker = open_picker(&dialog);
    appearance
        .frame_snapshot(&picker, &gio::File::for_path("target/midnight.png"))
        .unwrap();
    find_control(picker.upcast_ref(), "use-snapshot")
        .unwrap()
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    assert_eq!(appearance.prefs.borrow().mascot, Mascot::Favorite);
    assert!(appearance.prefs.borrow().custom_icon.is_some());
    assert_eq!(ide.logo.paintable(), ide.empty_logo.paintable());
    let pages = find("settings-pages").downcast::<gtk::Stack>().unwrap();
    find("mascot-pikachu")
        .downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    assert_eq!(
        ide.logo.icon_name().as_deref(),
        Some(Mascot::Pikachu.icon_name())
    );
    find("mascot-favorite")
        .downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    assert_eq!(
        ide.logo.paintable().and_downcast::<gtk::gdk::Texture>(),
        appearance.prefs.borrow().favorite
    );
    find("mascot-twig")
        .downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    find("custom-icon")
        .downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    context.block_on(glib::timeout_future(Duration::from_millis(180)));
    capture(&dialog, "target/custom-icon.png");
    find("pixel-art")
        .downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    find("event-animations")
        .downcast::<gtk::Switch>()
        .unwrap()
        .set_active(false);
    pages.set_visible_child_name("editor");
    let spaces = find("insert-spaces-instead-of-tabs")
        .downcast::<gtk::Switch>()
        .unwrap();
    assert!(spaces.is_active());
    find("tab-width-(columns)")
        .downcast::<gtk::SpinButton>()
        .unwrap()
        .set_value(2.);
    assert!(ide.position.text().ends_with("2 spaces"));
    spaces.set_active(false);
    assert!(ide.position.text().ends_with("Tabs: 2"));
    find("vim-bindings")
        .downcast::<gtk::Switch>()
        .unwrap()
        .set_active(true);
    assert!(main.vim.borrow().is_some());
    find("text-size-(px)")
        .downcast::<gtk::SpinButton>()
        .unwrap()
        .set_value(18.);
    find("wrap-long-lines")
        .downcast::<gtk::DropDown>()
        .unwrap()
        .set_selected(1);
    context.block_on(glib::timeout_future(Duration::from_millis(180)));
    capture(&dialog, "target/editor-settings.png");
    // Scrolling Editor in a short window must not move the theme grid.
    let editor = pages
        .visible_child()
        .unwrap()
        .downcast::<gtk::ScrolledWindow>()
        .unwrap();
    // Constrain the viewport directly; a tiling compositor can ignore resize requests.
    pages.set_margin_bottom((pages.height() - 320).max(0));
    let scroll = editor.vadjustment();
    wait_until(&context, || scroll.upper() > scroll.page_size() + 100.);
    scroll.set_value(100.);
    pages.set_visible_child_name("appearance");
    context.block_on(glib::timeout_future(Duration::from_millis(180)));
    for theme in [
        "theme-follow-gnome",
        "theme-ubuntu-light",
        "theme-ubuntu-dark",
    ] {
        let bounds = find(theme).compute_bounds(&pages).unwrap();
        assert!(bounds.y() > 0. && bounds.y() + bounds.height() <= pages.height() as f32);
    }
    capture(&dialog, "target/preferences-short.png");
    find("apply-settings")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    fs::remove_file(path).unwrap();
    let saved = Preferences::load(&config);
    assert!(saved.pixel_art && !saved.event_animations);
    assert_eq!(saved.favorite_name, "GO Snapshot");
    assert_eq!(saved.favorite.as_ref().unwrap().width(), 128);
    let icon = saved.active_icon().unwrap();
    assert_eq!((icon.width(), icon.height()), (128, 128));
    assert_eq!(
        icon.save_to_png_bytes(),
        appearance
            .prefs
            .borrow()
            .active_icon()
            .unwrap()
            .save_to_png_bytes()
    );
    assert_eq!(saved.theme, Theme::Paper);
    assert_eq!(saved.mascot, Mascot::Twig);
    assert_eq!(saved.size, 18);
    assert_eq!(saved.wrap, Wrap::Always);
    assert_eq!(saved.tab_width, 2);
    assert!(saved.vim && !saved.insert_spaces);
    assert_eq!(main.view.wrap_mode(), gtk::WrapMode::WordChar);
    assert!(!main.view.shows_line_numbers());
    assert!(!ide.footer.is_visible());
    assert_eq!(ide.split.direction(), gtk::TextDirection::Rtl);
    context.block_on(glib::timeout_future(Duration::from_millis(150)));
    capture(window.upcast_ref(), "target/paper.png");
    assert_eq!(main.text(), before);
    assert!(main.dirty());
    ide.open_file(&root.join("orbit/models.py"));
    assert!(!ide.active().unwrap().view.shows_line_numbers());
    let other = ide.active().unwrap();
    assert!(other.vim.borrow().is_some());
    let indent = || {
        let mut start = other.buffer.start_iter();
        let mut end = start;
        end.forward_to_line_end();
        other.view.indent_lines(&mut start, &mut end);
    };
    let original = other.text();
    indent();
    assert_eq!(other.text(), format!("\t{original}"));
    other.buffer.undo();
    appearance.change(|p| p.insert_spaces = true);
    indent();
    assert_eq!(other.text(), format!("  {original}"));
    other.buffer.undo();
    appearance.change(|p| {
        *p = Preferences {
            theme: Theme::Midnight,
            ..Preferences::default()
        }
    });
    main.select.emit_clicked();
    assert!(main.vim.borrow().is_none() && other.vim.borrow().is_none());
    assert!(ide.position.text().ends_with("4 spaces"));
    assert_eq!(ide.active().unwrap().path, root.join("main.py"));
    main.jump(11);
    window.lookup_action("run").unwrap().activate(None);
    wait_until(&context, || !ide.console.running());
    context.block_on(glib::timeout_future(Duration::from_millis(150)));
    assert!(!main.dirty());
    assert!(fs::read_to_string(&main.path).unwrap().contains("✓ done"));
    let output = ide.console.text();
    assert!(
        output.contains("Neptune") && output.contains("✓ done") && output.contains("exit code 0"),
        "{output}"
    );
    capture(window.upcast_ref(), "target/rebase-against-the-machine.png");
    check_workbench_tools(&ide, &main, &context);
    let bad_line = main.buffer.end_iter().line();
    main.buffer.insert(&mut main.buffer.end_iter(), "if True\n");
    wait_until(&context, || main.diagnostic.is_visible());
    main.diagnostic.emit_clicked();
    assert_eq!(
        main.buffer
            .iter_at_offset(main.buffer.cursor_position())
            .line(),
        bad_line
    );
    let mut end = main.buffer.end_iter();
    let mut start = main.buffer.iter_at_line(bad_line).unwrap();
    main.buffer.delete(&mut start, &mut end);
    wait_until(&context, || !main.diagnostic.is_visible());
    assert!(!main.dirty());
    main.close.emit_clicked();
    assert_eq!(ide.active().unwrap().path, root.join("orbit/models.py"));
    let reaction = |name| find_control(ide.overlay.upcast_ref(), name);
    check_avatar(&ide, &context);
    window.lookup_action("tests").unwrap().activate(None);
    wait_until(&context, || !ide.console.running());
    assert!(reaction("feedback-check").is_some());
    assert_eq!(ide.logo.opacity(), 0.);
    let report = ide.console.text();
    assert!(
        report.contains("Ran 2 tests") && report.contains("exit code 0"),
        "{report}"
    );
    let script = root.join("prompt.py");
    fs::write(&script, "input('waiting for input')\n").unwrap();
    ide.open_file(&script);
    window.lookup_action("run").unwrap().activate(None);
    wait_until(&context, || {
        ide.console.text().contains("waiting for input")
    });
    window.lookup_action("stop").unwrap().activate(None);
    wait_until(&context, || !ide.console.running());
    assert!(ide.console.text().contains("Process stopped"));
    assert!(reaction("feedback-error").is_none());
    assert!(reaction("feedback-check").is_none());
    let prompt = ide.active().unwrap();
    prompt.buffer.set_text("raise RuntimeError('oops')\n");
    window.lookup_action("run").unwrap().activate(None);
    wait_until(&context, || !ide.console.running());
    assert!(ide.console.text().contains("exit code 1"));
    assert!(reaction("feedback-check").is_none());
    assert!(!reaction("feedback-error").unwrap().can_target());
    let first = reaction("feedback-error").unwrap();
    window.lookup_action("run").unwrap().activate(None);
    wait_until(&context, || !ide.console.running());
    let next = reaction("feedback-error").unwrap();
    let dx = (next.margin_start() - first.margin_start()).abs();
    let dy = (next.margin_top() - first.margin_top()).abs();
    assert!(dx.max(dy) > 0 && dx.max(dy) <= 2, "{dx}, {dy}");
    assert_eq!(ide.logo.opacity(), 0.);
    context.block_on(glib::timeout_future(Duration::from_millis(120)));
    capture(window.upcast_ref(), "target/run-error.png");
    wait_until(&context, || reaction("feedback-error").is_none());
    wait_until(&context, || ide.logo.opacity() == 1.);
    common::conflict(&root, false).unwrap();
    let path = root.join("sample.py");
    let original = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("{original}\n<<<<<<< HEAD\nlabel = 'local'\n||||||| base\nlabel = 'base'\n=======\nlabel = 'remote'\n>>>>>>> other\n")).unwrap();
    ide.console.panel.set_visible(false);
    ide.open_file(&path);
    let conflict = ide.active().unwrap();
    assert!(conflict.merge_left.start_child().is_some());
    window.lookup_action("conflicts").unwrap().activate(None);
    ide.open_conflict("sample.py");
    assert!(Rc::ptr_eq(&conflict, &ide.active().unwrap()));
    assert!(conflict.text().contains("<<<<<<<"));
    for (theme, _) in Theme::ALL {
        appearance.change(|p| p.theme = theme);
        assert_eq!(conflict.buffer.style_scheme().unwrap().id(), "workbench");
    }
    assert!(errors.borrow().is_empty(), "{:?}", errors.borrow());
    context.block_on(glib::timeout_future(Duration::from_millis(150)));
    let control = |name| find_control(conflict.page.upcast_ref(), name).unwrap();
    let button = |name| control(name).downcast::<gtk::Button>().unwrap();
    let left = control("merge-ours-view")
        .downcast::<sourceview5::View>()
        .unwrap();
    let right = control("merge-theirs-view")
        .downcast::<sourceview5::View>()
        .unwrap();
    assert!(!left.is_editable() && conflict.view.is_editable() && !right.is_editable());
    let bounds = |v: &sourceview5::View| v.compute_bounds(&conflict.page).unwrap();
    assert!(bounds(&left).x() < bounds(&conflict.view).x());
    assert!(bounds(&conflict.view).x() < bounds(&right).x());
    assert_eq!(bounds(&left).y(), bounds(&conflict.view).y());
    assert_eq!(bounds(&right).y(), bounds(&conflict.view).y());
    let width = left.width();
    conflict.merge_left.set_position(width - 40);
    wait_until(&context, || left.width() < width);
    conflict.merge_left.set_position(width);
    assert!(!button("merge-stage").is_sensitive());
    button("merge-next").emit_clicked();
    let line = || {
        conflict
            .buffer
            .iter_at_offset(conflict.buffer.cursor_position())
            .line()
    };
    let second = line();
    assert!(second > 5);
    button("merge-previous").emit_clicked();
    assert_eq!(line(), 1);
    appearance.change(|p| p.theme = Theme::Midnight);
    context.block_on(glib::timeout_future(Duration::from_millis(500)));
    assert!(!conflict.diagnostic.is_visible());
    capture(window.upcast_ref(), "target/conflicts.png");
    let gutter = conflict.merge.borrow().as_ref().unwrap().gutter.clone();
    let gesture = conflict.merge.borrow().as_ref().unwrap().click.clone();
    let gutter_bounds = gutter.compute_bounds(&ide.overlay).unwrap();
    let center = (gutter_bounds.x() + gutter_bounds.width() * 0.5).round() as i32;
    let badge_x = || reaction("feedback-check").unwrap().margin_start() + 32;
    let click = |line: i32| {
        let iter = conflict.buffer.iter_at_line(line).unwrap();
        let area = conflict.view.iter_location(&iter);
        wait_until(&context, || gutter.query_activatable(&iter, &area));
        GutterRendererExt::activate(&gutter, &iter, &area, 1, gtk::gdk::ModifierType::empty(), 1);
    };
    // Click a different block from the cursor. The diff3 ancestor is not a choice.
    click(second);
    assert_eq!(badge_x(), center);
    assert!(!reaction("feedback-check").unwrap().can_target());
    context.block_on(glib::timeout_future(Duration::from_millis(120)));
    capture(window.upcast_ref(), "target/merge-accepted.png");
    wait_until(&context, || reaction("feedback-check").is_none());
    wait_until(&context, || ide.logo.opacity() == 1.);
    assert!(conflict.text().ends_with("label = 'local'\n"));
    assert!(conflict.text().contains("<<<<<<<"));
    button("merge-undo").emit_clicked();
    settings.set_gtk_enable_animations(false);
    let unresolved = conflict.text();
    click(second + 4);
    assert!(reaction("feedback-check").is_none());
    assert_eq!(ide.logo.opacity(), 1.);
    assert_eq!(conflict.text(), unresolved);
    button("merge-append").emit_clicked();
    assert!(
        conflict
            .text()
            .ends_with("label = 'local'\nlabel = 'remote'\n")
    );
    button("merge-undo").emit_clicked();
    settings.set_gtk_enable_animations(true);
    appearance.change(|p| p.event_animations = false);
    click(3);
    assert!(reaction("feedback-check").is_none());
    assert_eq!(ide.logo.opacity(), 1.);
    assert_eq!(conflict.text(), unresolved);
    button("merge-append").emit_clicked();
    assert!(conflict.text().contains("value = 1\nvalue = 2"));
    button("merge-undo").emit_clicked();
    assert!(conflict.text().contains("<<<<<<<"));
    appearance.change(|p| {
        p.event_animations = true;
        p.pixel_art = true;
    });
    click(5);
    assert_eq!(badge_x(), center - 6);
    assert!(reaction("feedback-check").is_some());
    assert_eq!(ide.logo.opacity(), 0.);
    context.block_on(glib::timeout_future(Duration::from_millis(120)));
    capture(window.upcast_ref(), "target/pixel-merge.png");
    assert_eq!(line(), second - 4);
    let ours = button("merge-ours");
    let point = gtk::graphene::Point::new(9., 7.);
    let click = ours.compute_point(&conflict.page, &point).unwrap();
    let expected = ours.compute_point(&ide.overlay, &point).unwrap();
    gesture.emit_by_name::<()>(
        "released",
        &[&1i32, &f64::from(click.x()), &f64::from(click.y())],
    );
    ours.emit_clicked();
    assert_eq!(badge_x(), expected.x().round() as i32 + 6);
    assert_eq!(
        reaction("feedback-check").unwrap().margin_top() + 32,
        expected.y().round() as i32
    );
    settings.set_gtk_enable_animations(animations);
    wait_until(&context, || button("merge-stage").is_sensitive());
    // A partial manual edit can leave a lone closing marker with no block.
    conflict.buffer.begin_user_action();
    conflict
        .buffer
        .insert(&mut conflict.buffer.end_iter(), ">>>>>>> other\n");
    conflict.buffer.end_user_action();
    wait_until(&context, || !button("merge-stage").is_sensitive());
    button("merge-undo").emit_clicked();
    wait_until(&context, || button("merge-stage").is_sensitive());
    appearance.change(|p| p.vim = true);
    assert!(conflict.vim.borrow().is_some());
    button("merge-stage").emit_clicked();
    assert!(conflict.vim.borrow().is_none());
    wait_until(&context, || !conflict.dirty());
    assert!(conflict.vim.borrow().is_some());
    assert!(conflict.merge_left.start_child().is_none());
    assert!(conflict.merge_right.end_child().is_none());
    assert_eq!(conflict.view.wrap_mode(), main.view.wrap_mode());
    assert!(
        workspace::merge::status(&root)
            .unwrap()
            .conflicts
            .is_empty()
    );
    assert_eq!(
        fs::read_to_string(&conflict.path).unwrap(),
        "# café\nvalue = 2\nprint(value)\n\nlabel = 'local'\n"
    );
    window.lookup_action("git").unwrap().activate(None);
    let panel = tool_window("git-panel");
    let diff = find_control(panel.upcast_ref(), "git-diff")
        .unwrap()
        .downcast::<gtk::TextView>()
        .unwrap()
        .buffer();
    wait_until(&context, || {
        diff.text(&diff.start_iter(), &diff.end_iter(), true)
            .contains("diff --git")
    });
    context.block_on(glib::timeout_future(Duration::from_millis(150)));
    capture(&panel, "target/git.png");
    panel.close();
    window.close();
}

#[test]
#[ignore = "requires a graphical session"]
fn merge_scroll() {
    if !isolated_gtk_test() {
        return;
    }
    gtk::init().unwrap();
    let app = application();
    app.register(gio::Cancellable::NONE).unwrap();
    let projects = ProjectWindow::attach(&app);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let context = &glib::MainContext::default();
    let file = |value: &str| {
        (0..160)
            .map(|i| {
                if i == 54 {
                    value.to_owned()
                } else {
                    format!("line_{i} = {i}\n")
                }
            })
            .collect::<String>()
    };
    common::conflict_with(
        root,
        false,
        &file("value = 0\n"),
        &file("value = 1\n"),
        &file("value = 2\nother = 3\nmore = 4\n"),
    )
    .unwrap();
    let appearance = Appearance::new(root.join("settings.json"), None);
    let ide = projects.start(&app, root, appearance.clone());
    ide.open_conflict("sample.py");
    let window = ide.window.upgrade().unwrap();
    let doc = ide.active().unwrap();
    let control = |name| find_control(doc.page.upcast_ref(), name).unwrap();
    let left = control("merge-ours-view")
        .downcast::<sourceview5::View>()
        .unwrap();
    let right = control("merge-theirs-view")
        .downcast::<sourceview5::View>()
        .unwrap();
    let click = |name| {
        control(name)
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked()
    };
    let scroll = doc.view.vadjustment().unwrap();
    let y = |view: &sourceview5::View, needle: &str| {
        let iter = view
            .buffer()
            .start_iter()
            .forward_search(needle, gtk::TextSearchFlags::TEXT_ONLY, None)
            .unwrap()
            .0;
        view.buffer_to_window_coords(
            gtk::TextWindowType::Widget,
            0,
            view.iter_location(&iter).y(),
        )
        .1
    };
    let aligned = |needle| {
        let positions = [&left, &doc.view, &right].map(|view| y(view, needle));
        assert!(
            positions[0].abs_diff(positions[1]) <= 1 && positions[1].abs_diff(positions[2]) <= 1,
            "{needle}: {positions:?}"
        );
    };
    let settle = || context.block_on(glib::timeout_future(Duration::from_millis(350)));
    wait_until(context, || {
        scroll.page_size() > 0. && scroll.upper() > 2. * scroll.page_size()
    });
    settle();
    let original = doc.text();
    assert!(!doc.dirty());
    assert!((0..doc.view.height()).contains(&y(&doc.view, "value = 1")));
    scroll.set_value(scroll.value() + f64::from(y(&doc.view, "line_50")) - 40.);
    settle();
    assert!(y(&doc.view, "line_50").abs_diff(40) <= 1);
    capture(window.upcast_ref(), "target/merge-scroll.png");
    aligned("line_50");
    aligned("line_56");
    assert_eq!(y(&left, "value = 1"), y(&doc.view, "value = 1"));
    assert_eq!(y(&right, "more = 4"), y(&doc.view, "more = 4"));
    scroll.set_value(scroll.value() + 850.);
    settle();
    aligned("line_98");
    click("merge-ours");
    settle();
    aligned("line_56");
    assert_eq!(doc.text(), file("value = 1\n"));
    doc.buffer.begin_user_action();
    doc.buffer
        .insert(&mut doc.buffer.start_iter(), "# new\n# lines\n");
    doc.buffer.end_user_action();
    settle();
    aligned("line_56");
    click("merge-undo");
    click("merge-undo");
    settle();
    assert_eq!(doc.text(), original);
    aligned("line_56");
    appearance.change(|p| {
        p.size = 21;
        p.compact = true;
        p.wrap = Wrap::Always;
    });
    settle();
    aligned("line_56");
    scroll.set_value(scroll.upper() - scroll.page_size());
    settle();
    aligned("line_159");
    window.close();
}

#[test]
#[ignore = "requires a graphical session"]
fn smart_merge() {
    if !isolated_gtk_test() {
        return;
    }
    gtk::init().unwrap();
    let app = application();
    app.register(gio::Cancellable::NONE).unwrap();
    let projects = ProjectWindow::attach(&app);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    common::conflict_with(
        root,
        false,
        "x = 0\ny = 0\n",
        "x = 1\ny = 0\n",
        "x = 0\ny = 2\n",
    )
    .unwrap();
    let path = root.join("sample.py");
    let first = fs::read_to_string(&path).unwrap();
    let second = "<<<<<<< ours\na = 1\n||||||| base\n=======\nb = 2\n>>>>>>> theirs\n";
    let last = "<<<<<<< ours\nz = 1\n=======\nz = 2\n>>>>>>> theirs\n";
    let original = format!("{first}{second}{last}");
    fs::write(&path, &original).unwrap();
    let ide = projects.start(
        &app,
        root,
        Appearance::new(root.join("settings.json"), None),
    );
    ide.open_conflict("sample.py");
    let doc = ide.active().unwrap();
    let control = |name| find_control(doc.page.upcast_ref(), name).unwrap();
    let click = |name| {
        control(name)
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked()
    };
    let count = control("merge-count").downcast::<gtk::Label>().unwrap();
    let context = &glib::MainContext::default();
    click("merge-both");
    wait_until(context, || count.text() == "Conflict 1 / 2");
    assert_eq!(doc.text(), format!("x = 1\ny = 2\n{second}{last}"));
    click("merge-undo");
    wait_until(context, || count.text().ends_with("/ 3"));
    click("merge-all");
    wait_until(context, || count.text() == "Conflict 1 / 1");
    assert_eq!(doc.text(), format!("x = 1\ny = 2\na = 1\nb = 2\n{last}"));
    assert!(!control("merge-stage").is_sensitive());
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    click("merge-undo");
    assert_eq!(doc.text(), original);
    ide.window.upgrade().unwrap().close();
}

#[test]
#[ignore = "requires a graphical session"]
fn switch_projects() {
    if !isolated_gtk_test() {
        return;
    }
    gtk::init().unwrap();
    let app = application();
    app.register(gio::Cancellable::NONE).unwrap();
    let projects = ProjectWindow::attach(&app);
    let temp = tempfile::tempdir().unwrap();
    let context = &glib::MainContext::default();
    let first = temp.path().join("first");
    fs::create_dir(&first).unwrap();
    let initial = first.join("main.py");
    fs::write(&initial, "print('first')\n").unwrap();
    let appearance = Appearance::new(temp.path().join("settings.json"), None);
    let ide = projects.start(&app, &first, appearance);
    let window = ide.window.upgrade().unwrap();
    wait_until(context, || window.width() > 0);
    let open = |path: &Path| app.open(&[gio::File::for_path(path)], "");
    let surface = window.surface().unwrap();
    let other = temp.path().join("second project");
    fs::create_dir(&other).unwrap();
    let file = other.join("main.py");
    fs::write(&file, "print('second')\n").unwrap();
    let doc = ide.active().unwrap();
    doc.buffer.insert(&mut doc.buffer.end_iter(), "# unsaved\n");
    open(&ide.root);
    assert!(Rc::ptr_eq(&doc, &ide.active().unwrap()));
    let prompt = || {
        gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Window>().ok())
            .find(|w| {
                w.is_visible()
                    && w.is_modal()
                    && w.transient_for().as_ref() == Some(window.upcast_ref())
            })
    };
    let answer = |label| {
        wait_until(context, || prompt().is_some());
        find_widget(prompt().unwrap().upcast_ref(), &|w| {
            w.downcast_ref::<gtk::Button>()
                .and_then(|b| b.label())
                .as_deref()
                == Some(label)
        })
        .and_downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
        wait_until(context, || prompt().is_none());
    };
    open(&other);
    answer("Cancel");
    assert!(doc.dirty());
    assert!(Rc::ptr_eq(
        &ide,
        projects.current.borrow().as_ref().unwrap()
    ));
    assert_eq!(fs::read_to_string(&initial).unwrap(), "print('first')\n");
    open(&other);
    answer("Save");
    wait_until(context, || {
        projects.current.borrow().as_ref().unwrap().root == other
    });
    assert_eq!(fs::read_to_string(&initial).unwrap(), doc.text());
    let next = projects.current.borrow().clone().unwrap();
    assert_eq!(next.root, other);
    assert_eq!(app.windows().len(), 1);
    assert_eq!(next.window.upgrade().as_ref(), Some(&window));
    assert_eq!(window.surface(), Some(surface));
    assert!(window.title().unwrap().contains("second project"));
    assert_eq!(next.docs.borrow().len(), 1);
    let main = next.active().unwrap();
    assert_eq!(main.path, file);
    main.buffer.set_text("print('saved')\n");
    window.lookup_action("save").unwrap().activate(None);
    assert_eq!(fs::read_to_string(&file).unwrap(), main.text());
    let another = other.join("extra.py");
    fs::write(&another, "").unwrap();
    open(&another);
    assert_eq!(next.active().unwrap().path, another);
    assert_eq!(next.docs.borrow().len(), 2);
    main.buffer.set_text("discard this\n");
    open(&ide.root);
    answer("Discard");
    wait_until(context, || {
        projects.current.borrow().as_ref().unwrap().root == first
    });
    assert_eq!(fs::read_to_string(&file).unwrap(), "print('saved')\n");
    assert_eq!(app.windows().len(), 1);
    let empty = temp.path().join("empty");
    fs::create_dir(&empty).unwrap();
    open(&empty);
    assert!(
        projects
            .current
            .borrow()
            .as_ref()
            .unwrap()
            .active()
            .is_none()
    );
    assert!(!window.lookup_action("save").unwrap().is_enabled());
    window.close();
}

fn check_avatar(ide: &Rc<Workbench>, context: &glib::MainContext) {
    let layer = ide.logo.parent().unwrap();
    let button = layer.parent().and_downcast::<gtk::Button>().unwrap();
    let window = ide.window.upgrade().unwrap();
    let frames = gtk::Snapshot::new();
    let paint = gtk::WidgetPaintable::new(Some(&layer));
    frames.scale(2., 2.);
    for (row, (mascot, pixel)) in [
        (Mascot::Sprout, false),
        (Mascot::Bloom, false),
        (Mascot::Snooze, true),
        (Mascot::Twig, false),
        (Mascot::Twig, true),
    ]
    .into_iter()
    .enumerate()
    {
        ide.appearance.change(|p| {
            p.mascot = mascot;
            p.pixel_art = pixel;
        });
        for (col, mood) in ["Wink", "Love", "Surprise", "Dance", "Nap", "Cheer", "Oops"]
            .iter()
            .enumerate()
        {
            match *mood {
                "Cheer" => ide.status_feedback(true),
                "Oops" => ide.status_feedback(false),
                _ => button.emit_clicked(),
            }
            assert_eq!(
                layer.last_child().unwrap().widget_name(),
                format!("avatar-{mood}")
            );
            assert_eq!(ide.logo.opacity(), 0.);
            context.block_on(glib::timeout_future(Duration::from_millis(270)));
            frames.save();
            frames.translate(&gtk::graphene::Point::new(
                col as f32 * 38.,
                row as f32 * 38.,
            ));
            wait_until(context, || {
                let frame = gtk::Snapshot::new();
                paint.snapshot(&frame, 32., 32.);
                if let Some(node) = frame.to_node() {
                    frames.append_node(&node);
                    return true;
                }
                false
            });
            frames.restore();
        }
    }
    window
        .renderer()
        .unwrap()
        .render_texture(frames.to_node().unwrap(), None)
        .save_to_png("target/avatar-reactions.png")
        .unwrap();
    for (mascot, pixel) in [(Mascot::Pikachu, false), (Mascot::Eevee, true)] {
        ide.appearance.change(|p| {
            p.mascot = mascot;
            p.pixel_art = pixel;
        });
        let original = (ide.logo.icon_name(), ide.logo.paintable());
        button.emit_clicked();
        let accent = layer.last_child().unwrap();
        assert!(accent.is::<gtk::DrawingArea>() && !accent.can_target());
        assert_eq!(ide.logo.opacity(), 1.);
        ide.status_feedback(false);
        assert!(accent.parent().is_none());
        assert_eq!(layer.last_child().unwrap().widget_name(), "avatar-Oops");
        assert_eq!((ide.logo.icon_name(), ide.logo.paintable()), original);
    }
    ide.appearance.change(|p| {
        p.mascot = Mascot::Sprout;
        p.pixel_art = false;
        p.event_animations = false;
    });
    button.emit_clicked();
    assert_eq!(ide.logo.opacity(), 1.);
    assert_eq!(layer.first_child(), layer.last_child());
    ide.appearance.change(|p| p.event_animations = true);
}

fn tool_window(name: &str) -> gtk::Window {
    gtk::Window::list_toplevels()
        .into_iter()
        .find(|w| w.is_visible() && w.widget_name() == name)
        .unwrap_or_else(|| panic!("Missing window {name}"))
        .downcast()
        .unwrap()
}

fn check_workbench_tools(ide: &Rc<Workbench>, main: &Rc<Document>, context: &glib::MainContext) {
    let window = ide.window.upgrade().unwrap();
    let invoke = |id| window.lookup_action(id).unwrap().activate(None);
    let saved = main.text();
    invoke("history");
    let history = tool_window("history");
    let restore = find_control(history.upcast_ref(), "restore-version")
        .unwrap()
        .downcast::<gtk::Button>()
        .unwrap();
    assert!(restore.is_sensitive());
    restore.emit_clicked();
    assert!(!main.text().contains("✓ done"));
    assert!(main.dirty());
    assert_eq!(fs::read_to_string(&main.path).unwrap(), saved);
    main.buffer.undo();
    assert_eq!(main.text(), saved);

    invoke("everywhere");
    let palette = tool_window("everywhere");
    let query = find_control(palette.upcast_ref(), "palette-query")
        .unwrap()
        .downcast::<gtk::SearchEntry>()
        .unwrap();
    let list = find_control(palette.upcast_ref(), "palette-results")
        .unwrap()
        .downcast::<gtk::ListBox>()
        .unwrap();
    query.set_text("@orbital_period");
    wait_until(context, || list.selected_row().is_some());
    query.set_text("orbit");
    context.block_on(glib::timeout_future(Duration::from_millis(150)));
    capture(&palette, "target/everywhere.png");
    query.set_text("@orbital_period");
    list.selected_row().unwrap().emit_activate();
    let models = ide.active().unwrap();
    assert_eq!(models.path, ide.root.join("orbit/models.py"));
    assert_eq!(
        models
            .buffer
            .iter_at_offset(models.buffer.cursor_position())
            .line(),
        8
    );
    ide.console.panel.set_visible(false);
    invoke("split");
    assert!(ide.is_pinned(&models));
    wait_until(context, || main.view.is_mapped() && models.view.is_mapped());
    context.block_on(glib::timeout_future(Duration::from_millis(140)));
    capture(window.upcast_ref(), "target/split.png");
    models.view.grab_focus();
    assert!(Rc::ptr_eq(&ide.active().unwrap(), &models));
    main.view.grab_focus();
    assert!(Rc::ptr_eq(&ide.active().unwrap(), main));
    invoke("split");
    assert!(ide.editors.end_child().is_none());
    assert!(!main.dirty());
    if env::var_os("RATM_TEST_JEDI").is_some() {
        let place = |line, col| {
            main.buffer
                .place_cursor(&main.buffer.iter_at_line_offset(line, col).unwrap())
        };
        place(18, 17);
        invoke("definition");
        wait_until(context, || {
            ide.active().unwrap().path.ends_with("orbit/catalog.py")
        });
        ide.active().unwrap().close.emit_clicked();
        main.select.emit_clicked();
        place(11, 6);
        invoke("rename");
        let rename = tool_window("rename-symbol");
        find_control(rename.upcast_ref(), "new-name")
            .unwrap()
            .downcast::<gtk::Entry>()
            .unwrap()
            .set_text("report_planet");
        find_control(rename.upcast_ref(), "preview-rename")
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        wait_until(context, || {
            gtk::Window::list_toplevels()
                .iter()
                .any(|w| w.is_visible() && w.widget_name() == "rename-preview")
        });
        let preview = tool_window("rename-preview");
        assert_eq!(main.text(), saved);
        find_control(preview.upcast_ref(), "apply-rename")
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        assert!(main.text().contains("def report_planet("));
        assert!(main.text().contains("print(report_planet("));
        assert_eq!(fs::read_to_string(&main.path).unwrap(), saved);
        main.buffer.undo();
        assert_eq!(main.text(), saved);
    }
    let db = ide.root.join("demo.sqlite");
    let output = std::process::Command::new("python3").args(["-I", "-S", "-c",
        "import sqlite3,sys; db=sqlite3.connect(sys.argv[1]); db.executescript('CREATE TABLE orbit(id); INSERT INTO orbit VALUES(1),(2);')"])
        .arg(&db).output().unwrap();
    assert!(output.status.success());
    ide.show_database(db);
    let database = tool_window("database");
    let tables = find_control(database.upcast_ref(), "db-tables").unwrap();
    let summary = find_control(database.upcast_ref(), "db-summary")
        .unwrap()
        .downcast::<gtk::Label>()
        .unwrap();
    wait_until(context, || tables.first_child().is_some());
    tables
        .first_child()
        .unwrap()
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    wait_until(context, || summary.text().starts_with("2 rows"));
    database.close();
    invoke("terminal");
    wait_until(context, || {
        ide.terminal.running() && ide.terminal.panel.is_mapped()
    });
    ide.terminal.send("printf 'ratm-%s\\n' interactive\r");
    wait_until(context, || ide.terminal.text().contains("ratm-interactive"));
    invoke("console");
    assert!(!ide.terminal.panel.get_visible());
    assert!(ide.terminal.running());
    invoke("terminal");
    assert!(ide.terminal.text().contains("ratm-interactive"));
    assert!(!ide.console.panel.get_visible());
    invoke("terminal");
    ide.terminal.stop();
    assert!(!ide.terminal.running());
    invoke("ssh");
    tool_window("ssh-project").close();
    invoke("docker");
    let docker = tool_window("docker");
    let run = find_control(docker.upcast_ref(), "docker-run").unwrap();
    assert!(!run.is_sensitive());
    find_control(docker.upcast_ref(), "docker-image")
        .unwrap()
        .downcast::<gtk::Entry>()
        .unwrap()
        .set_text("python:3.13");
    assert!(run.is_sensitive());
    docker.close();
}

fn open_picker(dialog: &gtk::Window) -> gtk::Window {
    find_control(dialog.upcast_ref(), "pokemon-go")
        .unwrap()
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    gtk::Window::list_toplevels()
        .into_iter()
        .find(|w| w.is_visible() && w.widget_name() == "pokemon-picker")
        .unwrap()
        .downcast()
        .unwrap()
}

fn check_caption(card: &gtk::Widget) {
    let caption = card
        .first_child()
        .unwrap()
        .last_child()
        .unwrap()
        .downcast::<gtk::Label>()
        .unwrap();
    let (ink, _) = caption.layout().pixel_extents();
    let top = caption.layout_offsets().1 + ink.y();
    let bottom = caption.height() - top - ink.height();
    assert!(
        top >= 2 && bottom >= 2,
        "{}: {top}px above, {bottom}px below",
        caption.text()
    );
}

pub fn find_control(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    find_widget(root, &|widget| widget.widget_name() == name)
}

fn find_widget(root: &gtk::Widget, matches: &impl Fn(&gtk::Widget) -> bool) -> Option<gtk::Widget> {
    if matches(root) {
        return Some(root.clone());
    }
    let mut next = root.first_child();
    while let Some(widget) = next {
        if let Some(control) = find_widget(&widget, matches) {
            return Some(control);
        }
        next = widget.next_sibling();
    }
    None
}

fn capture(window: &gtk::Window, path: &str) {
    capture_scaled(window, path, 1.);
}

fn capture_scaled(window: &gtk::Window, path: &str, scale: f32) {
    let paint = gtk::WidgetPaintable::new(Some(window));
    let context = glib::MainContext::default();
    for _ in 0..40 {
        let snapshot = gtk::Snapshot::new();
        snapshot.scale(scale, scale);
        paint.snapshot(&snapshot, window.width().into(), window.height().into());
        if let Some(node) = snapshot.to_node() {
            window
                .renderer()
                .unwrap()
                .render_texture(node, None)
                .save_to_png(path)
                .unwrap();
            return;
        }
        context.block_on(glib::timeout_future(Duration::from_millis(25)));
    }
    panic!("Window did not render for {path}");
}

fn wait_until(context: &glib::MainContext, condition: impl Fn() -> bool) {
    context.block_on(async {
        for _ in 0..120 {
            if condition() {
                return;
            }
            glib::timeout_future(Duration::from_millis(25)).await;
        }
        panic!("GUI condition timed out");
    });
}
