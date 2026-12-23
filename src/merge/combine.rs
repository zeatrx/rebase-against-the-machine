use super::Block;
use git2::{DiffOptions, Patch};
use std::ops::Range;

// Map line boundaries, not lines. An insertion has two edges at the same
// boundary. Inside a size-changing replacement there is no reliable cut.
fn boundaries(old: &str, new: &str) -> Option<Vec<Option<Range<usize>>>> {
    let mut options = DiffOptions::new();
    options.context_lines(0);
    let patch = Patch::from_buffers(
        old.as_bytes(),
        None,
        new.as_bytes(),
        None,
        Some(&mut options),
    )
    .ok()?;
    let count = old.lines().count();
    let mut map = Vec::with_capacity(count + 1);
    let mut pos = 0;
    for i in 0..patch.num_hunks() {
        let (hunk, _) = patch.hunk(i).ok()?;
        let removed = hunk.old_lines() as usize;
        let added = hunk.new_lines() as usize;
        // A zero-length Git range already gives the preceding line number.
        let start = hunk.old_start() as usize - usize::from(removed > 0);
        while map.len() < start {
            map.push(Some(pos..pos));
            pos += 1;
        }
        if removed == 0 {
            map.push(Some(pos..pos + added));
            pos += added + 1;
        } else {
            map.push(Some(pos..pos));
            for n in 1..removed {
                map.push((removed == added).then_some(pos + n..pos + n));
            }
            pos += added;
        }
    }
    while map.len() <= count {
        map.push(Some(pos..pos));
        pos += 1;
    }
    let end = new.lines().count();
    (map.last()?.as_ref()?.end == end).then_some(map)
}

struct Stage {
    text: String,
    to_base: Vec<Option<Range<usize>>>,
}

impl Stage {
    fn new(text: &str, base: &str) -> Option<Self> {
        let text = text.replace("\r\n", "\n");
        let to_base = boundaries(&text, base)?;
        // Include both line boundaries in the search, even at the file edges.
        let mut text = format!("\n{text}");
        if !text.ends_with('\n') {
            text.push('\n');
        }
        Some(Self { text, to_base })
    }

    fn locate(&self, side: &str) -> Option<Range<usize>> {
        let needle = format!("\n{}", side.replace("\r\n", "\n"));
        let offset = self.text.find(&needle)?;
        if side.is_empty() || self.text.rfind(&needle)? != offset {
            return None;
        }
        let start = self.text[..offset].bytes().filter(|&b| b == b'\n').count();
        let end = start + side.lines().count();
        Some(self.to_base.get(start)?.as_ref()?.start..self.to_base.get(end)?.as_ref()?.end)
    }
}

// Ordinary markers omit the ancestor. Never guess based on working-file
// line numbers: earlier resolutions or manual edits may have shifted them.
pub fn infer_bases(blocks: &mut [Block], base: &str, current: &str, incoming: &str) {
    if blocks.iter().all(|block| block.base.is_some()) {
        return;
    }
    let base = base.replace("\r\n", "\n");
    let (Some(ours), Some(theirs)) = (Stage::new(current, &base), Stage::new(incoming, &base))
    else {
        return;
    };
    let lines: Vec<_> = base.lines().collect();
    for block in blocks {
        if block.base.is_none()
            && let Some(range) = ours.locate(&block.current)
            && theirs.locate(&block.incoming).as_ref() == Some(&range)
            && let Some(slice) = lines.get(range)
        {
            let mut ancestor = String::new();
            for line in slice {
                ancestor.push_str(line);
                ancestor.push_str(block.line_ending());
            }
            block.base = Some(ancestor);
        }
    }
}

impl Block {
    pub(super) fn line_ending(&self) -> &'static str {
        if self.markers.start.ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        }
    }

    pub(super) fn conflict(&self, out: &mut String, base: &str, ours: &str, theirs: &str) {
        out.push_str(&self.markers.start);
        out.push_str(ours);
        if let Some(marker) = &self.markers.ancestor {
            out.push_str(marker);
            out.push_str(base);
        }
        out.push_str(&self.markers.separator);
        out.push_str(theirs);
        out.push_str(&self.markers.end);
    }

    pub(super) fn combine(&self) -> String {
        if self.current == self.incoming {
            return self.current.clone();
        }
        if let Some(base) = &self.base
            && let Some(merged) = self.merge_lines([base, &self.current, &self.incoming])
        {
            return merged;
        }
        let mut out = String::new();
        self.conflict(
            &mut out,
            self.base.as_deref().unwrap_or_default(),
            &self.current,
            &self.incoming,
        );
        out
    }

    pub(super) fn merge_lines(&self, texts: [&str; 3]) -> Option<String> {
        let ours = boundaries(texts[0], texts[1])?;
        let theirs = boundaries(texts[0], texts[2])?;
        let mut out = String::new();
        let lines = texts.map(|s| s.split_inclusive('\n').collect::<Vec<_>>());
        let mut start = [0; 3];
        let mut pending: Option<[usize; 3]> = None;
        let flush = |out: &mut String, from: [usize; 3], to: [usize; 3]| {
            let [o, l, r] = std::array::from_fn(|j| lines[j][from[j]..to[j]].concat());
            self.conflict(out, &o, &l, &r);
        };
        // Compare the smallest spans with known boundaries on all three
        // sides. Coalesce consecutive disagreements into one editable block.
        for (i, (a, b)) in ours.iter().zip(&theirs).enumerate() {
            let (Some(a), Some(b)) = (a, b) else { continue };
            for end in [[i, a.start, b.start], [i, a.end, b.end]] {
                if start == end {
                    continue;
                }
                let [old, left, right] = std::array::from_fn(|j| &lines[j][start[j]..end[j]]);
                let clean = if left == right || right == old {
                    Some(left)
                } else if left == old {
                    Some(right)
                } else {
                    None
                };
                if let Some(clean) = clean {
                    if let Some(from) = pending.take() {
                        flush(&mut out, from, start);
                        // An EOF marker without a newline can now be mid-file.
                        if !out.ends_with('\n') {
                            out.push_str(self.line_ending());
                        }
                    }
                    out.extend(clean.iter().copied());
                } else {
                    pending.get_or_insert(start);
                }
                start = end;
            }
        }
        if let Some(from) = pending {
            flush(&mut out, from, start);
        }
        Some(out)
    }
}
