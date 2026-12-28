use crate::{
    Workbench,
    editor::Document,
    ui::*,
    workspace::merge::{self, Block, Choice},
};
use sourceview5::{gio, glib, gtk, prelude::*};
use std::{cell::Cell, rc::Rc};

mod alignment;

pub struct MergeView {
    pub gutter: sourceview5::GutterRendererText,
    sides: [sourceview5::View; 2],
    alignment: alignment::Alignment,
    heading: gtk::Box,
    stages: Option<[String; 3]>,
    blocks: Vec<Block>,
    current: gtk::TextTag,
    incoming: gtk::TextTag,
    count: gtk::Label,
    choices: gtk::Box,
    stage: gtk::Button,
    active: Cell<Option<usize>>,
    pub click: gtk::GestureClick,
    point: Rc<Cell<Option<gtk::graphene::Point>>>,
    check_index: Cell<usize>,
    pending: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Previous,
    Next,
    MergeAll,
    Accept(Choice),
    Gutter(usize),
}

// All editor and gutter coordinates are zero-based. Count from the end for
// the separator so that an optional diff3 ancestor is never treated as ours.
fn inline_choice(block: &Block, line: usize) -> Option<Choice> {
    if line == block.first_line - 1 {
        Some(Choice::Current)
    } else if line == block.last_line - 1 {
        Some(Choice::Incoming)
    } else if line == block.last_line - 2 - block.incoming.lines().count() {
        Some(Choice::Both)
    } else {
        None
    }
}

fn selected(blocks: &[Block], line: usize) -> usize {
    let next = blocks.partition_point(|b| b.last_line <= line);
    if next == blocks.len() { 0 } else { next }
}

fn tint(buffer: &gtk::TextBuffer, color: &str) -> gtk::TextTag {
    let tag = gtk::TextTag::builder()
        .paragraph_background_rgba(&gtk::gdk::RGBA::parse(color).unwrap())
        .build();
    buffer.tag_table().add(&tag);
    tag
}

fn highlight(buf: &gtk::TextBuffer, tag: &gtk::TextTag, start: usize, end: usize) {
    if let Some(first) = buf.iter_at_line(start as i32) {
        let last = buf
            .iter_at_line(end as i32)
            .unwrap_or_else(|| buf.end_iter());
        buf.apply_tag(tag, &first, &last);
    }
}

const OURS: &str = "rgba(36, 185, 125, 0.19)";
const THEIRS: &str = "rgba(82, 146, 255, 0.22)";

fn heading(title: &str, caption: &str, class: &str) -> gtk::Box {
    let heading = row(8);
    heading.add_css_class("comparison");
    heading.add_css_class(class);
    heading.append(&label(title, "strong"));
    let detail = flexible(caption, "muted");
    detail.set_tooltip_text(Some(caption));
    heading.append(&detail);
    heading
}

impl Document {
    fn close_merge(&self, appearance: &crate::Appearance) {
        if let Some(mut ui) = self.merge.take() {
            ui.alignment.clear(&self.view, &ui.sides);
            self.page.remove_controller(&ui.click);
            ViewExt::gutter(&self.view, gtk::TextWindowType::Left).remove(&ui.gutter);
            self.buffer.tag_table().remove(&ui.current);
            self.buffer.tag_table().remove(&ui.incoming);
            self.merge_left.set_start_child(gtk::Widget::NONE);
            self.merge_right.set_end_child(gtk::Widget::NONE);
            self.result.remove(&ui.heading);
            self.view.remove_css_class("merge-code");
            appearance.wrap_view(&self.view, self.view.has_css_class("narrow"));
            clear(&self.merge_panel);
        }
    }

    pub fn sync_merge_scroll(&self, value: f64) {
        // GTK can change the scroll range while we update the alignment tags.
        if let Ok(state) = self.merge.try_borrow()
            && let Some(ui) = state.as_ref()
        {
            for view in &ui.sides {
                view.vadjustment().unwrap().set_value(value);
            }
        }
    }

    fn gutter_choice(&self, line: usize) -> Option<Choice> {
        let state = self.merge.borrow();
        let ui = state.as_ref()?;
        if ui.pending {
            return None;
        }
        let block = ui.blocks.get(selected(&ui.blocks, line))?;
        inline_choice(block, line)
    }

    pub fn queue_merge_update(self: &Rc<Self>) {
        let mut state = self.merge.borrow_mut();
        let Some(ui) = state.as_mut() else { return };
        if ui.pending {
            return;
        }
        ui.pending = true;
        // A replacement and an undo can each emit several intermediate changes.
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = doc)]
            self,
            move || doc.refresh_merge()
        ));
    }

    fn refresh_merge(&self) {
        let mut state = self.merge.borrow_mut();
        let Some(ui) = state.as_mut() else { return };
        ui.pending = false;
        ui.active.set(None);
        let buf = &self.buffer;
        let text = buf.text(&buf.start_iter(), &buf.end_iter(), true);
        let parsed = merge::blocks(&text);
        let resolved = matches!(&parsed, Ok(blocks) if blocks.is_empty())
            && merge::first_marker_line(&text).is_none();
        ui.blocks = parsed.unwrap_or_default();
        ui.choices.set_sensitive(!ui.blocks.is_empty());
        ui.stage.set_sensitive(resolved);
        ui.gutter.set_visible(!ui.blocks.is_empty());
        ui.gutter.queue_draw();
        for tag in [&ui.current, &ui.incoming] {
            buf.remove_tag(tag, &buf.start_iter(), &buf.end_iter());
        }
        for block in &ui.blocks {
            highlight(
                buf.upcast_ref(),
                &ui.current,
                block.first_line - 1,
                block.first_line + block.current.lines().count(),
            );
            highlight(
                buf.upcast_ref(),
                &ui.incoming,
                block.last_line - 1 - block.incoming.lines().count(),
                block.last_line,
            );
        }
        if ui.blocks.is_empty() {
            ui.count.set_text(if resolved {
                "Resolved"
            } else {
                "Check markers"
            });
            for view in &ui.sides {
                let buf = view.buffer();
                let tag = buf.tag_table().lookup("change").unwrap();
                buf.remove_tag(&tag, &buf.start_iter(), &buf.end_iter());
            }
        }
        ui.alignment
            .update(&self.view, &ui.sides, &text, &ui.blocks);
        drop(state);
        self.sync_merge_scroll(self.view.vadjustment().unwrap().value());
        self.focus_merge_block();
    }

    pub fn focus_merge_block(&self) {
        let state = self.merge.borrow();
        let Some(ui) = state.as_ref() else { return };
        if ui.pending || ui.blocks.is_empty() {
            return;
        }
        let line = self
            .buffer
            .iter_at_offset(self.buffer.cursor_position())
            .line() as usize;
        let index = selected(&ui.blocks, line);
        if ui.active.replace(Some(index)) == Some(index) {
            return;
        }
        ui.count
            .set_text(&format!("Conflict {} / {}", index + 1, ui.blocks.len()));
        let block = &ui.blocks[index];
        for (side, (view, target)) in ui
            .sides
            .iter()
            .zip([&block.current, &block.incoming])
            .enumerate()
        {
            let buf = view.buffer();
            let tag = buf.tag_table().lookup("change").unwrap();
            buf.remove_tag(&tag, &buf.start_iter(), &buf.end_iter());
            let len = target.lines().count();
            let line = if side == 0 {
                block.first_line
            } else {
                block.last_line - 1 - len
            };
            if len > 0
                && let Some(start) = ui.alignment.side_line(side, line)
                && let Some(first) = buf.iter_at_line(start as i32)
            {
                let last = buf
                    .iter_at_line((start + len) as i32)
                    .unwrap_or_else(|| buf.end_iter());
                if buf.text(&first, &last, true).as_str() == target {
                    buf.apply_tag(&tag, &first, &last);
                }
            }
        }
    }
}

impl Workbench {
    pub fn show_conflicts(self: &Rc<Self>) {
        self.sidebar.reset("Conflicts");
        let list = &self.sidebar.contents;
        let state = match merge::status(&self.root) {
            Ok(state) => state,
            Err(error) => {
                let info = label(&error.to_string(), "muted");
                info.set_wrap(true);
                list.append(&info);
                return;
            }
        };
        if state.conflicts.is_empty() {
            list.append(&label("No unmerged files", "muted"));
            return;
        }
        let summary = format!("{} unmerged  ·  {}", state.conflicts.len(), state.operation);
        list.append(&label(&summary, "strong"));
        for side in [state.current_label, state.incoming_label] {
            let caption = flexible(&side, "muted");
            caption.set_tooltip_text(Some(&side));
            list.append(&caption);
        }
        for path in state.conflicts {
            let item = row(8);
            item.append(&file_icon(path.as_ref()));
            item.append(&flexible(&path, "filename"));
            let button = gtk::Button::builder()
                .child(&item)
                .tooltip_text(&path)
                .build();
            button.add_css_class("item");
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = ide)]
                self,
                move |_| ide.open_conflict(&path)
            ));
            list.append(&button);
        }
    }

    pub fn open_conflict(self: &Rc<Self>, path: &str) {
        let snapshot = match merge::inspect(&self.root, path) {
            Ok(snapshot) => snapshot,
            Err(error) => return self.message("Cannot compare file", &format!("{error:#}")),
        };
        self.open_document(&self.root.join(path), Some(snapshot));
    }

    pub fn show_merge(self: &Rc<Self>, doc: &Rc<Document>, snapshot: merge::Conflict) {
        if !doc.saved_text_matches(&snapshot.working) {
            return self.message(
                "The file changed on disk",
                "Keep a copy of any edits, then close and reopen this tab.",
            );
        }
        doc.close_merge(&self.appearance);
        let side = |title: &str, caption: &str, text: Option<&str>, class: &str, color: &str| {
            let pane = column(0);
            pane.append(&heading(title, caption, class));
            let buffer = sourceview5::Buffer::new(None);
            buffer.set_language(doc.buffer.language().as_ref());
            buffer.set_text(&text.unwrap_or("(absent)").replace("\r\n", "\n"));
            buffer.tag_table().add(
                &gtk::TextTag::builder()
                    .name("change")
                    .background_rgba(&gtk::gdk::RGBA::parse(color).unwrap())
                    .build(),
            );
            let view = sourceview5::View::with_buffer(&buffer);
            view.set_widget_name(&format!("merge-{class}-view"));
            view.add_css_class("merge-code");
            view.set_editable(false);
            view.set_cursor_visible(false);
            view.set_monospace(true);
            self.appearance.style_view(&view);
            view.set_left_margin(8);
            let scrolled = scroll(&view);
            scrolled.vadjustment().connect_changed(glib::clone!(
                #[weak]
                doc,
                move |side| side.set_value(doc.view.vadjustment().unwrap().value())
            ));
            pane.append(&scrolled);
            (pane, view)
        };
        let (left, current) = side(
            "Current",
            &snapshot.current_label,
            snapshot.current.as_deref(),
            "ours",
            OURS,
        );
        let (right, incoming) = side(
            "Incoming",
            &snapshot.incoming_label,
            snapshot.incoming.as_deref(),
            "theirs",
            THEIRS,
        );
        let heading = heading(
            "Result",
            &format!("{} · Editable", name(&doc.path)),
            "result",
        );
        doc.result.prepend(&heading);
        doc.view.add_css_class("merge-code");
        doc.view.set_wrap_mode(gtk::WrapMode::None);
        doc.merge_left.set_start_child(Some(&left));
        doc.merge_right.set_end_child(Some(&right));
        // Give the center extra room for the choice gutter once allocated.
        left.add_tick_callback(glib::clone!(
            #[weak]
            doc,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move |_, _| {
                let width = doc.merge_left.width();
                if width == 0 || doc.view.height() == 0 {
                    return glib::ControlFlow::Continue;
                }
                let outer = (width - 100).max(0) / 3;
                doc.merge_left.set_position(outer);
                doc.merge_right.set_position(width - 2 * outer - 10);
                doc.queue_merge_update();
                // The initial jump may precede the editor's first allocation.
                doc.view
                    .scroll_to_mark(&doc.buffer.get_insert(), 0.1, true, 0., 0.35);
                glib::ControlFlow::Break
            }
        ));
        let bar = row(7);
        bar.add_css_class("bar");
        let count = label("", "strong");
        count.set_widget_name("merge-count");
        bar.append(&count);
        let choices = row(4);
        for (title, action, class) in [
            ("↑ Prev", Action::Previous, "previous"),
            ("↓ Next", Action::Next, "next"),
            ("Current", Action::Accept(Choice::Current), "ours"),
            ("Both", Action::Accept(Choice::Both), "both"),
            ("Incoming", Action::Accept(Choice::Incoming), "theirs"),
            ("Append both", Action::Accept(Choice::AppendBoth), "append"),
            ("Merge non-conflicting", Action::MergeAll, "all"),
        ] {
            let button = gtk::Button::with_label(title);
            match action {
                Action::Accept(Choice::Both) => button.set_tooltip_text(Some(
                    "Merge independent edits by YAML key, Python or Bash name, or line · Leave conflicts marked",
                )),
                Action::Accept(Choice::AppendBoth) => button.set_tooltip_text(Some(
                    "Insert Current followed by Incoming, including duplicate lines",
                )),
                Action::MergeAll => button.set_tooltip_text(Some(
                    "Apply Both to every conflict in this file · Undo as one edit",
                )),
                _ => {}
            }
            button.add_css_class(class);
            button.set_widget_name(&format!("merge-{class}"));
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = ide)]
                self,
                #[weak]
                doc,
                move |button| ide.resolve_block(&doc, action, button.upcast_ref())
            ));
            choices.append(&button);
        }
        bar.append(&choices);
        let undo = gtk::Button::with_label("↶ Undo");
        undo.set_widget_name("merge-undo");
        undo.set_tooltip_text(Some("Undo the last edit · Ctrl+Z"));
        doc.buffer
            .bind_property("can-undo", &undo, "sensitive")
            .sync_create()
            .build();
        undo.connect_clicked(glib::clone!(
            #[weak]
            doc,
            move |_| {
                doc.buffer.undo();
                doc.view.grab_focus();
            }
        ));
        bar.append(&undo);
        bar.append(&flexible("", "spacer"));
        let stage = gtk::Button::with_label("Save & stage");
        stage.set_widget_name("merge-stage");
        stage.set_tooltip_text(Some(
            "Resolve all blocks before saving and staging this file",
        ));
        stage.add_css_class("stage");
        stage.connect_clicked(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            doc,
            move |_| ide.stage_resolution(&doc)
        ));
        bar.append(&stage);
        let actions = scroll(&bar);
        actions.set_vexpand(false);
        actions.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        doc.merge_panel.append(&actions);
        // The GLib builder sinks the widget's floating reference before insertion.
        let gutter = sourceview5::GutterRendererText::builder()
            .width_request(86)
            .build();
        gutter.set_tooltip_text(Some(
            "Current or Incoming selects a side · Both merges independent edits",
        ));
        gutter.connect_query_data(glib::clone!(#[weak] doc, move |renderer, _, line| {
            renderer.set_markup(match doc.gutter_choice(line as usize) {
                Some(Choice::Current) => "<span size='small' weight='bold' background='#9be3c2' foreground='#163e32'> Current </span>",
                Some(Choice::Both) => "<span size='small' weight='bold' background='#e1ca95' foreground='#4a3518'> Both </span>",
                Some(Choice::Incoming) => "<span size='small' weight='bold' background='#accaff' foreground='#1b365e'> Incoming </span>",
                None | Some(Choice::AppendBoth) => "",
            });
        }));
        gutter.connect_query_activatable(glib::clone!(
            #[weak]
            doc,
            #[upgrade_or]
            false,
            move |_, iter, _| doc.gutter_choice(iter.line() as usize).is_some()
        ));
        gutter.connect_activate(glib::clone!(
            #[weak(rename_to = ide)]
            self,
            #[weak]
            doc,
            move |renderer, iter, _, button, _, presses| {
                if button == 1 && presses == 1 && doc.merge_panel.is_sensitive() {
                    ide.resolve_block(
                        &doc,
                        Action::Gutter(iter.line() as usize),
                        renderer.upcast_ref(),
                    );
                }
            }
        ));
        ViewExt::gutter(&doc.view, gtk::TextWindowType::Left).insert(&gutter, 0);
        // The gutter activates on press, buttons on release. Observe both before
        // the edit scrolls the view, without claiming either gesture.
        let click = gtk::GestureClick::builder()
            .button(1)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let point = Rc::new(Cell::new(None));
        let remember = glib::clone!(
            #[strong]
            point,
            move |_: &gtk::GestureClick, _, x: f64, y: f64| {
                point.set(Some(gtk::graphene::Point::new(x as f32, y as f32)));
                // A later keyboard activation should use the control's center.
                let point = point.clone();
                glib::idle_add_local_once(move || point.set(None));
            }
        );
        click.connect_pressed(remember.clone());
        click.connect_released(remember);
        doc.page.add_controller(click.clone());
        doc.merge.replace(Some(MergeView {
            click,
            point,
            check_index: Cell::default(),
            gutter,
            sides: [current, incoming],
            heading,
            alignment: alignment::Alignment::new(&doc.view),
            stages: match (snapshot.base, snapshot.current, snapshot.incoming) {
                (Some(base), Some(current), Some(incoming)) => Some([base, current, incoming]),
                _ => None,
            },
            blocks: Vec::new(),
            count,
            choices,
            stage,
            active: Cell::new(None),
            pending: false,
            current: tint(doc.buffer.upcast_ref(), OURS),
            incoming: tint(doc.buffer.upcast_ref(), THEIRS),
        }));
        doc.refresh_merge();
        let first = doc
            .merge
            .borrow()
            .as_ref()
            .and_then(|ui| ui.blocks.first().map(|b| b.first_line));
        if let Some(line) = first {
            doc.clear_diagnostic();
            doc.jump(line as i32 - 1);
        }
    }

    fn resolve_block(&self, doc: &Document, action: Action, anchor: &gtk::Widget) {
        let buf = &doc.buffer;
        let text = buf.text(&buf.start_iter(), &buf.end_iter(), true);
        let mut blocks = match merge::blocks(&text) {
            Ok(blocks) => blocks,
            Err(error) => return self.message("Check conflict markers", &error.to_string()),
        };
        if blocks.is_empty() {
            self.status.set_text("No conflict blocks remaining");
            return;
        }
        let line = match action {
            Action::Gutter(line) => line,
            _ => buf.iter_at_offset(buf.cursor_position()).line() as usize,
        };
        let index = selected(&blocks, line);
        let block = &blocks[index];
        let choice = match action {
            Action::Accept(choice) => choice,
            Action::MergeAll => Choice::Both,
            Action::Gutter(line) => {
                let Some(choice) = inline_choice(block, line) else {
                    return;
                };
                choice
            }
            Action::Previous | Action::Next => {
                let target = match action {
                    Action::Previous => (index + blocks.len() - 1) % blocks.len(),
                    _ => (index + 1) % blocks.len(),
                };
                return doc.jump(blocks[target].first_line as i32 - 1);
            }
        };
        let start = block.first_line - 1;
        let all = matches!(action, Action::MergeAll);
        if matches!(choice, Choice::Both)
            && let Some(ui) = doc.merge.borrow().as_ref()
            && let Some([base, current, incoming]) = &ui.stages
        {
            let targets = if all {
                &mut blocks[..]
            } else {
                &mut blocks[index..=index]
            };
            merge::infer_bases(targets, base, current, incoming);
        }
        let edits = merge::edits(&doc.path, &text, &blocks, |i| {
            (all || i == index).then_some(choice)
        });
        if edits.is_empty() {
            doc.jump(if all { blocks[0].first_line - 1 } else { start } as i32);
            self.status
                .set_text("No independent changes found · Choose a side or edit the conflict");
            return;
        }
        if self.animations_enabled()
            && let Some(ui) = doc.merge.borrow().as_ref()
            && let Some(bounds) = anchor.compute_bounds(&self.overlay)
        {
            let point = ui
                .point
                .take()
                .and_then(|p| doc.page.compute_point(&self.overlay, &p))
                .filter(|p| bounds.contains_point(p))
                .unwrap_or_else(|| {
                    let mut y = bounds.height() * 0.5;
                    if let Action::Gutter(line) = action {
                        let pos = doc
                            .view
                            .iter_location(&buf.iter_at_line(line as i32).unwrap());
                        y = doc
                            .view
                            .buffer_to_window_coords(
                                gtk::TextWindowType::Widget,
                                0,
                                pos.y() + pos.height() / 2,
                            )
                            .1 as f32;
                    }
                    gtk::graphene::Point::new(bounds.x() + bounds.width() * 0.5, bounds.y() + y)
                });
            let offsets = [0, -6, 6];
            let index = ui.check_index.get();
            ui.check_index.set((index + 1) % offsets.len());
            let center = (
                point.x().round() as i32 + offsets[index],
                point.y().round() as i32,
            );
            crate::feedback::show(self, anchor, Some(center), true);
        }
        buf.begin_user_action();
        // Work backwards so earlier line numbers survive later replacements.
        for (block, replacement) in edits.iter().rev() {
            let mut a = buf.iter_at_line(block.first_line as i32 - 1).unwrap();
            let mut b = buf
                .iter_at_line(block.last_line as i32)
                .unwrap_or_else(|| buf.end_iter());
            buf.delete(&mut a, &mut b);
            buf.insert(&mut a, replacement);
        }
        buf.end_user_action();
        let text = buf.text(&buf.start_iter(), &buf.end_iter(), true);
        let remaining = merge::blocks(&text).unwrap_or_default();
        let next = selected(&remaining, if all { 0 } else { start });
        doc.jump(remaining.get(next).unwrap_or(edits[0].0).first_line as i32 - 1);
    }

    pub fn stage_resolution(self: &Rc<Self>, doc: &Rc<Document>) {
        let path = doc
            .path
            .strip_prefix(&self.root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let snapshot = match merge::inspect(&self.root, &path) {
            Ok(s) if doc.saved_text_matches(&s.working) => s,
            Ok(_) => {
                return self.message(
                    "Cannot stage",
                    "The file changed on disk. Reopen it before staging.",
                );
            }
            Err(error) => return self.message("Cannot stage", &format!("{error:#}")),
        };
        let text = doc.text();
        let root = self.root.clone();
        doc.merge_panel.set_sensitive(false);
        doc.view.set_editable(false);
        let ide = self.clone();
        let doc = doc.clone();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || {
                merge::apply(&root, &path, &snapshot.version, &text, true).map(|_| text)
            })
            .await;
            doc.merge_panel.set_sensitive(true);
            doc.view.set_editable(true);
            ide.status_feedback(matches!(result, Ok(Ok(_))));
            match result {
                Ok(Ok(text)) => {
                    let previous = doc.saved_text();
                    doc.record_save(text);
                    doc.close_merge(&ide.appearance);
                    ide.status.set_text(&format!("Staged {}", name(&doc.path)));
                    if previous != doc.text() {
                        ide.remember(&doc, &previous);
                    }
                    if ide.sidebar.is_conflicts() && ide.sidebar.panel.is_visible() {
                        ide.show_conflicts();
                    }
                }
                Ok(Err(error)) => ide.message("Cannot stage", &format!("{error:#}")),
                Err(_) => ide.message("Cannot stage", "The merge worker stopped."),
            }
        });
    }
}
