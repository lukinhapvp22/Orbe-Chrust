// Search displayed text runs in layout order. Offsets refer to UTF-8 bytes,
// as required by Blitz text selection. Lowercasing can change byte lengths.
use blitz_dom::{ScrollBehavior, ScrollLogicalPosition};
use blitz_html::HtmlDocument;
use blitz_traits::NodeId;
use std::collections::HashSet;
#[derive(Default)]
pub struct Search {
    pub query: String,
    pub count: usize,
    pub current: usize,
}
fn occurrences(s: &str, needle: &str, limit: usize) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return vec![];
    }
    if s.is_ascii() {
        return s
            .to_ascii_lowercase()
            .match_indices(needle)
            .take(limit)
            .map(|(start, v)| (start, start + v.len()))
            .collect();
    }
    let mut lower = String::new();
    let mut map = vec![];
    for (offset, c) in s.char_indices() {
        for v in c.to_lowercase() {
            lower.push(v);
            map.extend(std::iter::repeat_n(
                (offset, offset + c.len_utf8()),
                v.len_utf8(),
            ))
        }
    }
    lower
        .match_indices(needle)
        .take(limit)
        .map(|(start, v)| (map[start].0, map[start + v.len() - 1].1))
        .collect()
}
impl Search {
    pub fn update(&mut self, doc: &mut HtmlDocument, delta: i32) {
        let mut found = vec![];
        let needle = self.query.to_lowercase();
        if !needle.is_empty() {
            let mut visited = HashSet::<NodeId>::new();
            let mut stack = doc
                .try_root_element()
                .map(|n| vec![n.id])
                .unwrap_or_default();
            while let Some(id) = stack.pop() {
                if !visited.insert(id) {
                    continue;
                }
                let Some(node) = doc.get_node(id) else {
                    continue;
                };
                if let Some(layout) = node
                    .element_data()
                    .and_then(|e| e.inline_layout_data.as_ref())
                {
                    for (start, end) in occurrences(&layout.text, &needle, 10000 - found.len()) {
                        found.push((id, start, end))
                    }
                }
                if found.len() >= 10000 {
                    break;
                }
                let children = node.layout_children.borrow();
                stack.extend(
                    children
                        .as_ref()
                        .unwrap_or(&node.children)
                        .iter()
                        .copied()
                        .rev(),
                );
            }
        }
        self.count = found.len();
        if found.is_empty() {
            self.current = 0;
            doc.clear_text_selection();
            return;
        }
        self.current = if delta == 0 {
            0
        } else {
            (self.current as i32 + delta).rem_euclid(self.count as i32) as usize
        };
        let (id, a, b) = found[self.current];
        doc.set_text_selection(id, a, id, b);
        doc.scroll_into_view(
            id,
            ScrollBehavior::Instant,
            ScrollLogicalPosition::Center,
            ScrollLogicalPosition::Nearest,
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offset() {
        let s = "İ Árvore e árvore";
        let result = occurrences(s, "árvore", 10);
        assert_eq!(result.len(), 2);
        assert_eq!(&s[result[0].0..result[0].1], "Árvore");
    }
    #[test]
    fn matches_and_wrap() {
        use blitz_traits::{
            shell::{ColorScheme, Viewport},
            time::Timestamp,
        };
        let mut doc = HtmlDocument::from_html(
            "<p>Olá mundo</p><p>Mais um Mundo</p><script>mundo</script>",
            Default::default(),
        );
        doc.set_viewport(Viewport::new(680, 420, 1., ColorScheme::Light));
        doc.resolve_frame(Timestamp::ZERO);
        let mut search = Search {
            query: "MUNDO".into(),
            ..Default::default()
        };
        search.update(&mut doc, 0);
        assert_eq!(search.count, 2);
        assert_eq!(doc.get_selected_text().as_deref(), Some("mundo"));
        search.update(&mut doc, -1);
        assert_eq!(doc.get_selected_text().as_deref(), Some("Mundo"));
        search.update(&mut doc, 1);
        assert_eq!(search.current, 0);
        search.query.clear();
        search.update(&mut doc, 0);
        assert!(!doc.has_text_selection())
    }
}
