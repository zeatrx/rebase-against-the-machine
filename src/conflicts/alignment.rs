use crate::workspace::merge::Block;
use git2::{DiffOptions, Patch};
use sourceview5::{GutterRendererText, View, gtk, prelude::*};
use std::collections::HashMap;

// Each result line owns a row, plus any lines found only in a side pane
// immediately after it. Slot zero holds insertions before the first line.
fn slots(result: &str, side: &str, blocks: &[Block], incoming: bool) -> Option<Vec<usize>> {
    let mut lines: Vec<_> = result.split('\n').collect();
    for block in blocks {
        // The same text can occur in both alternatives, or in a diff3 base.
        // Only let the relevant alternative match this side's source lines.
        let start = block.first_line - 1;
        let end = block.last_line;
        let keep = if incoming {
            end - 1 - block.incoming.lines().count()..end - 1
        } else {
            start + 1..start + 1 + block.current.lines().count()
        };
        lines[start..keep.start].fill("\x01");
        lines[keep.end..end].fill("\x01");
    }
    let mut counts = vec![1; lines.len() + 1];
    counts[0] = 0;
    // GTK counts a final empty paragraph. Make it explicit in both buffers.
    let result = lines.join("\n") + "\n";
    let side = format!("{side}\n");
    let mut options = DiffOptions::new();
    options.context_lines(0);
    let patch = Patch::from_buffers(
        result.as_bytes(),
        None,
        side.as_bytes(),
        None,
        Some(&mut options),
    )
    .ok()?;
    for i in 0..patch.num_hunks() {
        let (hunk, _) = patch.hunk(i).ok()?;
        let old = hunk.old_lines() as usize;
        let new = hunk.new_lines() as usize;
        let start = hunk.old_start() as usize - usize::from(old > 0);
        if old > new {
            counts[start + new + 1..=start + old].fill(0);
        } else {
            counts[start + old] += new - old;
        }
    }
    Some(counts)
}

// (number of real lines before a gap, number of display rows to leave free).
type Gap = (usize, usize);

fn gaps(left: &[usize], right: &[usize]) -> [Vec<Gap>; 3] {
    let mut gaps = [vec![], vec![], vec![]];
    let mut lines = [0; 3];
    for (i, (&a, &b)) in left.iter().zip(right).enumerate() {
        let counts = [a, usize::from(i != 0), b];
        let height = *counts.iter().max().unwrap();
        for pane in 0..3 {
            lines[pane] += counts[pane];
            let missing = height - counts[pane];
            if missing == 0 {
                continue;
            }
            if let Some((line, rows)) = gaps[pane].last_mut()
                && *line == lines[pane]
            {
                *rows += missing;
            } else {
                gaps[pane].push((lines[pane], missing));
            }
        }
    }
    gaps
}

pub(super) struct Alignment {
    margins: (i32, i32),
    tags: [Vec<gtk::TextTag>; 3],
    renderers: Vec<(GutterRendererText, f32, i32)>,
    positions: [Vec<usize>; 2],
}

impl Alignment {
    pub fn new(result: &View) -> Self {
        Self {
            margins: (result.top_margin(), result.bottom_margin()),
            tags: Default::default(),
            renderers: Vec::new(),
            positions: Default::default(),
        }
    }

    pub fn side_line(&self, side: usize, line: usize) -> Option<usize> {
        self.positions[side].get(line).copied()
    }

    pub fn clear(&mut self, result: &View, [left, right]: &[View; 2]) {
        self.positions = Default::default();
        for (renderer, align, pad) in self.renderers.drain(..) {
            renderer.set_yalign(align);
            renderer.set_ypad(pad);
        }
        for (view, tags) in [left, result, right].into_iter().zip(&mut self.tags) {
            let table = view.buffer().tag_table();
            for tag in tags.drain(..) {
                table.remove(&tag);
            }
            view.set_top_margin(self.margins.0);
            view.set_bottom_margin(self.margins.1);
        }
    }

    pub fn update(&mut self, result: &View, sides: &[View; 2], text: &str, blocks: &[Block]) {
        self.clear(result, sides);
        let counts = |view: &View, incoming| {
            let buf = view.buffer();
            let side = buf.text(&buf.start_iter(), &buf.end_iter(), true);
            slots(text, &side, blocks, incoming)
        };
        let [left, right] = sides;
        let (Some(a), Some(b)) = (counts(left, false), counts(right, true)) else {
            return;
        };
        let height = result.line_yrange(&result.buffer().start_iter()).1;
        for ((view, gaps), tags) in [left, result, right]
            .into_iter()
            .zip(gaps(&a, &b))
            .zip(&mut self.tags)
        {
            // GtkSourceView normally centers line numbers within the entire
            // paragraph, including our extra space after the source line.
            let gutter = ViewExt::gutter(view, gtk::TextWindowType::Left);
            let mut child = gutter.first_child();
            while let Some(widget) = child {
                child = widget.next_sibling();
                if let Ok(renderer) = widget.downcast::<GutterRendererText>() {
                    self.renderers
                        .push((renderer.clone(), renderer.yalign(), renderer.ypad()));
                    renderer.set_yalign(0.);
                    renderer.set_ypad(view.pixels_above_lines());
                }
            }
            let buf = view.buffer();
            let mut spacing = HashMap::new();
            for (line, rows) in gaps {
                let pixels = rows as i32 * height;
                if line == 0 {
                    view.set_top_margin(self.margins.0 + pixels);
                } else if line == buf.line_count() as usize {
                    view.set_bottom_margin(self.margins.1 + pixels);
                } else {
                    // Layout tags leave text, selection, undo and line numbers intact.
                    let tag = spacing.entry(pixels).or_insert_with(|| {
                        let tag = gtk::TextTag::builder()
                            .pixels_below_lines(view.pixels_below_lines() + pixels)
                            .build();
                        buf.tag_table().add(&tag);
                        tag
                    });
                    super::highlight(&buf, tag, line - 1, line);
                }
            }
            tags.extend(spacing.into_values());
        }
        self.positions = [a, b].map(|mut counts| {
            for i in 1..counts.len() {
                counts[i] += counts[i - 1];
            }
            counts
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::merge;

    #[test]
    fn alternatives_align_with_their_own_copy_and_common_tail() {
        let text = "top\n<<<<<<< ours\nshared\nleft\n||||||| base\nshared\n=======\nshared\nright\n>>>>>>> theirs\ntail\n";
        let blocks = merge::blocks(text).unwrap();
        let a = slots(text, "top\nshared\nleft\ntail\n", &blocks, false).unwrap();
        let b = slots(text, "top\nshared\nright\ntail\n", &blocks, true).unwrap();
        assert_eq!(
            gaps(&a, &b),
            [vec![(1, 1), (3, 6)], vec![], vec![(1, 6), (3, 1)]]
        );
    }

    #[test]
    fn independent_insertions_leave_space_in_other_panes() {
        let text = "a\nb\nc";
        let a = slots(text, "extra\na\nb\nc", &[], false).unwrap();
        let b = slots(text, "a\none\ntwo\nb\nc", &[], true).unwrap();
        assert_eq!(
            gaps(&a, &b),
            [vec![(2, 2)], vec![(0, 1), (1, 2)], vec![(0, 1)]]
        );
    }
}
