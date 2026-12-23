use super::*;
use std::{fs, time::Duration};

fn until(ready: impl Fn() -> bool) {
    glib::MainContext::default().block_on(async {
        for _ in 0..200 {
            glib::timeout_future(Duration::from_millis(20)).await;
            if ready() {
                return;
            }
        }
        panic!("Timed out waiting for debugger");
    });
}

#[test]
#[ignore = "requires a graphical session and python3"]
fn debug_window() {
    if !crate::gui_test::isolated_gtk_test() {
        return;
    }
    gtk::init().unwrap();
    let app = crate::application();
    app.register(gio::Cancellable::NONE).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let main = root.join("main.py");
    fs::write(&main, "x = 10\nx += 5\nprint(x)\n").unwrap();
    let appearance = crate::Appearance::new(root.join("appearance.json"), None);
    let ide = crate::ProjectWindow::attach(&app).start(&app, root, appearance);
    let doc = ide.active().unwrap();
    assert!(!ide.debugger.running());
    doc.view.emit_by_name::<()>(
        "line-mark-activated",
        &[
            &doc.buffer.iter_at_line(2).unwrap(),
            &1u32,
            &gtk::gdk::ModifierType::empty(),
            &1i32,
        ],
    );
    assert_eq!(
        doc.buffer.source_marks_at_line(2, Some(BREAKPOINT)).len(),
        1
    );
    doc.buffer
        .insert(&mut doc.buffer.start_iter(), "# comment\n");
    ide.debug_file();
    let session = ide.debugger.session.borrow().clone().unwrap();
    until(|| session.frame.borrow().is_some());
    assert_eq!(session.frame.borrow().as_ref().unwrap().line, 2);
    session
        .controls
        .first_child()
        .unwrap()
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    until(|| session.frame.borrow().is_some());
    assert_eq!(session.frame.borrow().as_ref().unwrap().line, 4);
    assert!(
        session
            .frame
            .borrow()
            .as_ref()
            .unwrap()
            .variables
            .contains("x : int = 15")
    );
    doc.jump(0);
    session.location.emit_clicked();
    assert_eq!(
        doc.buffer
            .iter_at_offset(doc.buffer.cursor_position())
            .line(),
        3
    );
    ide.toggle_breakpoint();
    assert!(
        doc.buffer
            .source_marks_at_line(3, Some(BREAKPOINT))
            .is_empty()
    );
    session.window.close();
    until(|| !ide.debugger.running());
    assert!(doc.buffer.source_marks_at_line(3, Some(CURRENT)).is_empty());
    glib::MainContext::default()
        .block_on(session.child.wait_future())
        .unwrap();
    assert!(session.child.has_signaled());
    assert!(ide.debugger.session.borrow().is_none());
    // Stopping a running program must not wait for another Python prompt.
    doc.buffer.set_text("import time\ntime.sleep(3)\n");
    ide.debug_file();
    let session = ide.debugger.session.borrow().clone().unwrap();
    until(|| session.frame.borrow().is_some());
    session.resume(&ide, "continue");
    glib::MainContext::default().block_on(glib::timeout_future(Duration::from_millis(50)));
    session.stop.emit_clicked();
    glib::MainContext::default()
        .block_on(session.child.wait_future())
        .unwrap();
    assert!(session.child.has_signaled());
    session.window.close();
    doc.buffer.set_text("raise ValueError('test failure')\n");
    ide.debug_file();
    let session = ide.debugger.session.borrow().clone().unwrap();
    until(|| session.frame.borrow().is_some());
    session.window.settings().set_gtk_enable_animations(true);
    session.resume(&ide, "continue");
    until(|| !ide.debugger.running());
    assert!(session.status.text().contains("exit code 1"));
    assert_eq!(
        session
            .window
            .child()
            .unwrap()
            .last_child()
            .unwrap()
            .widget_name(),
        "feedback-error"
    );
    session.window.close();
    ide.window.upgrade().unwrap().close();
}
