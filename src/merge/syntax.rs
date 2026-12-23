//! Match complete declarations in their original context. Copy source slices,
//! not a pretty-printed syntax tree: quoting, comments and line endings matter.
use super::{Block, LIMIT};
use anyhow::{Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::Path,
};
use tree_sitter::{Node, Parser, Tree};

fn yaml(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("yaml" | "yml")
    )
}

fn parser(path: &Path, text: &str) -> Option<Parser> {
    let ext = path.extension().and_then(|s| s.to_str());
    let interpreter = text.strip_prefix("#!").and_then(|s| {
        let mut words = s.lines().next()?.split_whitespace();
        let tool = words.next()?.rsplit('/').next()?;
        if tool == "env" {
            words.next()
        } else {
            Some(tool)
        }
    });
    let language = if yaml(path) {
        tree_sitter_yaml::LANGUAGE
    } else if matches!(ext, Some("py" | "pyi")) || matches!(interpreter, Some("python" | "python3"))
    {
        tree_sitter_python::LANGUAGE
    } else if matches!(ext, Some("sh" | "bash"))
        || matches!(path.file_name()?.to_str()?, ".bashrc" | ".bash_profile")
        || interpreter == Some("bash")
    {
        tree_sitter_bash::LANGUAGE
    } else {
        return None;
    };
    let mut parser = Parser::new();
    parser.set_language(&language.into()).ok()?;
    Some(parser)
}

fn mapping_key<'a>(pair: Node, text: &'a str) -> Option<&'a str> {
    let key = pair.child_by_field_name("key")?;
    let raw = &text[key.byte_range()];
    let name = match key.kind() {
        "flow_node" if key.named_child(0)?.kind() == "plain_scalar" => {
            // A quoted string and a YAML number or boolean are different keys.
            (key.named_child(0)?.named_child(0)?.kind() == "string_scalar").then_some(raw)?
        }
        "flow_node" | "string" => {
            let quote = raw.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
            raw.strip_prefix(quote)?.strip_suffix(quote)?
        }
        _ => return None,
    };
    (!name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "_-.".contains(c)))
    .then_some(name)
}

pub(super) fn check_yaml_keys(path: &Path, text: &str) -> Result<()> {
    if !yaml(path) {
        return Ok(());
    }
    let Some(tree) = parser(path, text).and_then(|mut p| p.parse(text, None)) else {
        return Ok(());
    };
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if matches!(node.kind(), "block_mapping" | "flow_mapping") {
            let mut keys = HashSet::new();
            for pair in node.named_children(&mut node.walk()) {
                if let Some(key) = mapping_key(pair, text) {
                    ensure!(
                        keys.insert(key),
                        "Duplicate YAML key '{key}' at line {}",
                        pair.start_position().row + 1
                    );
                }
            }
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Ok(());
            }
        }
    }
}

struct View {
    text: String,
    tree: Tree,
    ranges: Vec<Range<usize>>,
}

// Parsing each fragment in isolation would see declarations inside strings,
// heredocs and YAML block scalars. Parse each whole projection just once.
pub(super) struct Views([View; 3]);

impl Views {
    pub(super) fn new(path: &Path, text: &str, blocks: &[Block]) -> Option<Self> {
        let mut parser = parser(path, text)?;
        let mut project = |side: fn(&Block) -> &str| {
            let mut source = String::new();
            let mut ranges = Vec::new();
            let mut offset = 0;
            for block in blocks {
                source.push_str(&text[offset..block.start]);
                let start = source.len();
                source.push_str(side(block));
                if source.len() > LIMIT {
                    return None;
                }
                ranges.push(start..source.len());
                offset = block.end;
            }
            source.push_str(&text[offset..]);
            if source.len() > LIMIT {
                return None;
            }
            let tree = parser.parse(&source, None)?;
            (!tree.root_node().has_error()).then_some(View {
                text: source,
                tree,
                ranges,
            })
        };
        Some(Self([
            project(|b| b.base.as_deref().unwrap_or(&b.current))?,
            project(|b| &b.current)?,
            project(|b| &b.incoming)?,
        ]))
    }

    pub(super) fn combine(&self, index: usize, block: &Block) -> Option<String> {
        let spans = self.0.each_ref().map(|view| Span {
            view,
            range: view.ranges[index].clone(),
        });
        merge(block, spans.each_ref(), 0)
    }
}

struct Span<'a> {
    view: &'a View,
    range: Range<usize>,
}

struct Entry<'a> {
    raw: &'a str,
    kind: &'a str,
    body: Option<Span<'a>>,
}

#[derive(Default)]
struct Group<'a> {
    order: Vec<&'a str>,
    entries: HashMap<&'a str, Entry<'a>>,
    indent: Option<usize>,
}

fn python_literal(value: Node, text: &str) -> bool {
    match value.kind() {
        "integer" | "float" | "true" | "false" | "none" => true,
        "string" => {
            !value
                .named_children(&mut value.walk())
                .any(|n| n.kind() == "interpolation")
                && !text[value.byte_range()].contains('\n')
        }
        _ => false,
    }
}

fn name<'a>(node: Node, text: &'a str) -> Option<&'a str> {
    let field = |key| node.child_by_field_name(key);
    match node.kind() {
        "block_mapping_pair" => mapping_key(node, text),
        "pair" if python_literal(field("value")?, text) => mapping_key(node, text),
        "decorated_definition" => name(field("definition")?, text),
        "class_definition" | "function_definition" => Some(&text[field("name")?.byte_range()]),
        "expression_statement" | "declaration_command" if node.named_child_count() == 1 => {
            name(node.named_child(0)?, text)
        }
        "assignment" => {
            let target = field("left")?;
            let value = field("right")?;
            if target.kind() != "identifier"
                || field("type").is_some()
                || !python_literal(value, text)
            {
                return None;
            }
            Some(&text[target.byte_range()])
        }
        "variable_assignment" => {
            let target = field("name")?;
            let raw = &text[node.byte_range()];
            (target.kind() == "variable_name"
                && !raw.contains("+=")
                && !raw.contains(['$', '`', '(', '~', '\\']))
            .then(|| &text[target.byte_range()])
        }
        _ => None,
    }
}

fn trivia(text: &str) -> bool {
    text.lines()
        .all(|s| s.trim().is_empty() || s.trim_start().starts_with('#'))
}

impl<'a> Span<'a> {
    fn text(&self) -> &'a str {
        &self.view.text[self.range.clone()]
    }

    fn first_entry(&self) -> Option<Node<'a>> {
        let text = &self.view.text;
        let mut offset = self.range.start;
        let end = self.range.end;
        while offset < end {
            let line = text[offset..end].split_inclusive('\n').next()?;
            if !trivia(line) {
                break;
            }
            offset += line.len();
        }
        let first = end - text[offset..end].trim_start().len();
        if first >= end {
            return None;
        }
        let mut node = self
            .view
            .tree
            .root_node()
            .named_descendant_for_byte_range(first, first + 1)?;
        loop {
            let parent = node.parent()?;
            if matches!(
                parent.kind(),
                "block_mapping" | "module" | "program" | "dictionary"
            ) || (parent.kind() == "block" && parent.parent()?.kind() == "class_definition")
            {
                break;
            }
            node = parent;
        }
        (node.start_byte() == first).then_some(node)
    }

    fn group(&self) -> Option<Group<'a>> {
        let mut group = Group::default();
        if self.range.is_empty() {
            return Some(group);
        }
        let text = &self.view.text;
        let mut node = self.first_entry()?;
        let mut offset = self.range.start;
        let end = self.range.end;
        loop {
            let key = name(node, text)?;
            let indent = node.start_position().column;
            if *group.indent.get_or_insert(indent) != indent
                || !trivia(&text[offset..node.start_byte()])
            {
                return None;
            }
            let last = node.start_byte() + text[node.byte_range()].trim_end().len();
            let tail = text.get(last..end)?.split_inclusive('\n').next()?;
            let suffix = if node.kind() == "pair" {
                // Never splice two final dictionary entries lacking a comma.
                tail.trim_start().strip_prefix(',')?
            } else {
                tail
            };
            if !trivia(suffix) {
                return None;
            }
            let mut next = last + tail.len();
            if text[next..end].trim().is_empty() {
                next = end;
            }
            let raw = &text[offset..next];
            let body = if matches!(node.kind(), "block_mapping_pair" | "class_definition") {
                let start = node.start_byte() + text[node.start_byte()..next].find('\n')? + 1;
                (start < last).then_some(Span {
                    view: self.view,
                    range: start..next,
                })
            } else {
                None
            };
            let entry = Entry {
                raw,
                body,
                kind: node.kind(),
            };
            if group.entries.insert(key, entry).is_some() {
                return None;
            }
            group.order.push(key);
            if next == end {
                return Some(group);
            }
            offset = next;
            loop {
                node = node.next_named_sibling()?;
                if node.kind() != "comment" {
                    break;
                }
            }
            if node.start_byte() < offset || node.start_byte() >= end {
                return None;
            }
        }
    }
}

// Preserve each side's placement around shared names. Only accept a reorder
// when one side retained the original order and neither changed the key set.
fn order<'a>([base, left, right]: [&Group<'a>; 3]) -> Option<Vec<&'a str>> {
    // A deleted name plus a new one could be a rename. Do not separate it
    // from a competing edit or rename on the other side.
    for (side, other) in [(left, right), (right, left)] {
        if side.order.iter().any(|k| !base.entries.contains_key(k))
            && base.entries.iter().any(|(key, old)| {
                !side.entries.contains_key(key)
                    && other
                        .entries
                        .get(key)
                        .is_none_or(|entry| entry.raw != old.raw)
            })
        {
            return None;
        }
    }
    for (original, changed) in [(left, right), (right, left)] {
        if original.order == base.order
            && changed.order.len() == base.order.len()
            && changed.order.iter().all(|k| base.entries.contains_key(k))
        {
            return Some(changed.order.clone());
        }
    }
    let mut result = Vec::new();
    let mut incoming = right.order.iter().copied().peekable();
    for &key in &left.order {
        if right.entries.contains_key(key) {
            while incoming
                .peek()
                .is_some_and(|k| !left.entries.contains_key(k))
            {
                result.push(incoming.next()?);
            }
            if incoming.next()? != key {
                return None;
            }
        }
        result.push(key);
    }
    result.extend(incoming);
    Some(result)
}

fn merge(block: &Block, spans: [&Span; 3], depth: usize) -> Option<String> {
    if depth > 32 {
        return None;
    }
    let [base, left, right] = spans.map(Span::group);
    let groups = [base?, left?, right?];
    let mut indents = groups.iter().filter_map(|g| g.indent);
    let indent = indents.next()?;
    let mut out = String::new();
    let Some(order) = order(groups.each_ref()).filter(|_| indents.all(|i| i == indent)) else {
        let [base, left, right] = spans.map(Span::text);
        block.conflict(&mut out, base, left, right);
        return Some(out);
    };
    for key in order {
        let entries = groups.each_ref().map(|g| g.entries.get(key));
        let [old, ours, theirs] = entries.map(|e| e.map_or("", |e| e.raw));
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(block.line_ending());
        }
        if ours == theirs || theirs == old {
            out.push_str(ours);
        } else if ours == old {
            out.push_str(theirs);
        } else if let Some(merged) = merge_entry(block, entries, depth) {
            out.push_str(&merged);
        } else {
            block.conflict(&mut out, old, ours, theirs);
        }
    }
    Some(out)
}

fn merge_entry(block: &Block, entries: [Option<&Entry>; 3], depth: usize) -> Option<String> {
    let [old, Some(left), Some(right)] = entries else {
        return None;
    };
    if left.kind != right.kind || old.is_some_and(|e| e.kind != left.kind) {
        return None;
    }
    if matches!(left.kind, "function_definition" | "decorated_definition") {
        return block.merge_lines([old?.raw, left.raw, right.raw]);
    }
    let a = left.body.as_ref()?;
    let b = right.body.as_ref()?;
    let header = left.raw.strip_suffix(a.text())?;
    if right.raw.strip_suffix(b.text())? != header {
        return None;
    }
    let empty = Span {
        view: a.view,
        range: 0..0,
    };
    let base = match old {
        Some(entry) => {
            let body = entry.body.as_ref()?;
            if entry.raw.strip_suffix(body.text())? != header {
                return None;
            }
            body
        }
        None if left.kind == "block_mapping_pair" => &empty,
        None => return None,
    };
    let body = merge(block, [base, a, b], depth + 1)?;
    (!body.is_empty()).then(|| format!("{header}{body}"))
}
