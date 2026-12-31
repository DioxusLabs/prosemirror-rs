use super::{util, Index, Node, Schema, Text};
use derivative::Derivative;
use displaydoc::Display;
use serde::{Deserialize, Serialize, Serializer};
use std::borrow::Cow;
use std::ops::RangeBounds;
use std::sync::Arc;
use thiserror::Error;

#[derive(Copy, Clone, Debug, Error, Display, PartialEq, Eq)]
pub enum IndexError {
    /// Index is out of bounds {0}
    OutOfBounds(usize),
    /// Index {0} is inside a character
    InsideCharacter(usize),
}

/// A fragment represents a node's collection of child nodes.
///
/// Like nodes, fragments are persistent data structures, and you should not mutate them or their
/// content. Rather, you create new instances whenever needed. The API tries to make this easy.
///
/// Clones share their children, so cloning takes constant time.
#[derive(Derivative, Deserialize, Eq)]
#[derivative(Debug(bound = ""), Clone(bound = ""))]
#[serde(from = "Vec<S::Node>")]
pub struct Fragment<S: Schema> {
    /// The children, shared between clones. `None` when empty, so that `EMPTY` can be a constant.
    inner: Option<Arc<Vec<S::Node>>>,
    size: usize,
}

impl<S: Schema> PartialEq for Fragment<S> {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size
            && (matches!((&self.inner, &other.inner), (Some(a), Some(b)) if Arc::ptr_eq(a, b))
                || self.children() == other.children())
    }
}

impl<S: Schema> Fragment<S> {
    fn from_parts(children: Vec<S::Node>, size: usize) -> Self {
        Fragment {
            inner: (!children.is_empty()).then(|| Arc::new(children)),
            size,
        }
    }

    /// An empty fragment
    pub const EMPTY: Self = Fragment {
        inner: None,
        size: 0,
    };
    /// Reference to an empty fragment
    pub const EMPTY_REF: &'static Self = &Self::EMPTY;

    /// Slice a fragment by child index (no node splitting).
    pub fn cut_by_index(&self, from: usize, to: usize) -> Self {
        if from == to {
            return Fragment::new();
        }
        if from == 0 && to == self.child_count() {
            return self.clone();
        }
        Fragment::from(self.children()[from..to].to_vec())
    }

    /// Prepend a single node to this fragment.
    pub fn add_to_start(&self, node: S::Node) -> Self {
        let node_size = node.node_size();
        let mut new_inner = Vec::with_capacity(self.child_count() + 1);
        new_inner.push(node);
        new_inner.extend_from_slice(self.children());
        Fragment::from_parts(new_inner, self.size + node_size)
    }

    /// Append a single node to this fragment.
    pub fn add_to_end(&self, node: S::Node) -> Self {
        let node_size = node.node_size();
        let mut new_inner = self.children().to_vec();
        new_inner.push(node);
        Fragment::from_parts(new_inner, self.size + node_size)
    }

    /// Iterate over children calling `f(node, offset, index)`.
    pub fn for_each<F: FnMut(&S::Node, usize, usize)>(&self, mut f: F) {
        let mut pos = 0;
        for (i, child) in self.children().iter().enumerate() {
            f(child, pos, i);
            pos += child.node_size();
        }
    }

    /// Get the node at the given document position within this fragment.
    /// Walks down the tree until finding the node that covers the position.
    pub fn node_at(&self, pos: usize) -> Option<&S::Node> {
        let mut remaining = pos;
        for child in self.children() {
            let end = child.node_size();
            if end > remaining {
                if child.is_leaf() || remaining == 0 {
                    return Some(child);
                }
                // For non-leaf nodes, descend into content (skip the opening token)
                if let Some(content) = child.content() {
                    return content.node_at(remaining - 1);
                }
                return Some(child);
            }
            remaining -= end;
        }
        None
    }

    /// Create a new empty fragment
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a fragment from an array of nodes, joining adjacent text nodes
    /// with the same marks (matching ProseMirror JS `Fragment.fromArray`).
    pub fn from_array(mut nodes: Vec<S::Node>) -> Self {
        if nodes.is_empty() {
            return Fragment::new();
        }
        let mut result = vec![nodes.remove(0)];
        for node in nodes {
            let last = result.last_mut().unwrap();
            if let Some(n1) = last.text_node() {
                if let Some(n2) = n1.same_markup(&node) {
                    let mid =
                        n1.with_text(Text::from(n1.text.as_str().to_owned() + n2.text.as_str()));
                    *last = S::Node::from(mid);
                    continue;
                }
            }
            result.push(node);
        }
        Fragment::from(result)
    }

    /// The size of the fragment, which is the total of the size of its content nodes.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Get a slice to all child nodes
    pub fn children(&self) -> &[S::Node] {
        self.inner.as_deref().map_or(&[], Vec::as_slice)
    }

    /// The first child of the fragment wrapped in `Some`, or `None` if it is empty.
    pub fn first_child(&self) -> Option<&S::Node> {
        self.children().first()
    }

    /// The last child of the fragment wrapped in `Some`, or `None` if it is empty.
    pub fn last_child(&self) -> Option<&S::Node> {
        self.children().last()
    }

    /// The number of child nodes in this fragment.
    pub fn child_count(&self) -> usize {
        self.children().len()
    }

    /// Find the first position at which this fragment and another fragment differ,
    /// or `None` if they are the same.
    pub fn find_diff_start(&self, other: &Fragment<S>, pos: usize) -> Option<usize> {
        let mut i = 0;
        let mut pos = pos;
        loop {
            if i == self.child_count() || i == other.child_count() {
                return if self.child_count() == other.child_count() {
                    None
                } else {
                    Some(pos)
                };
            }
            let child_a = &self.children()[i];
            let child_b = &other.children()[i];
            if child_a == child_b {
                pos += child_a.node_size();
                i += 1;
                continue;
            }
            if !child_a.same_markup(child_b) {
                return Some(pos);
            }
            if let (Some(a), Some(b)) = (child_a.text_node(), child_b.text_node()) {
                if a.text != b.text {
                    let same: usize = (a.text.as_str().chars())
                        .zip(b.text.as_str().chars())
                        .take_while(|(a, b)| a == b)
                        .map(|(c, _)| c.len_utf16())
                        .sum();
                    return Some(pos + same);
                }
            }
            if child_a.child_count() > 0 || child_b.child_count() > 0 {
                if let (Some(a_content), Some(b_content)) = (child_a.content(), child_b.content()) {
                    if let Some(inner) = a_content.find_diff_start(b_content, pos + 1) {
                        return Some(inner);
                    }
                }
            }
            pos += child_a.node_size();
            i += 1;
        }
    }

    /// Find the last positions at which this fragment and another fragment differ,
    /// scanning from the end. Returns `None` if they are the same.
    pub fn find_diff_end(
        &self,
        other: &Fragment<S>,
        mut pos_a: usize,
        mut pos_b: usize,
    ) -> Option<(usize, usize)> {
        let mut i_a = self.child_count();
        let mut i_b = other.child_count();
        loop {
            if i_a == 0 || i_b == 0 {
                return if i_a == i_b {
                    None
                } else {
                    Some((pos_a, pos_b))
                };
            }
            i_a -= 1;
            i_b -= 1;
            let child_a = &self.children()[i_a];
            let child_b = &other.children()[i_b];
            let size = child_a.node_size();
            if child_a == child_b {
                pos_a -= size;
                pos_b -= size;
                continue;
            }
            if !child_a.same_markup(child_b) {
                return Some((pos_a, pos_b));
            }
            if let (Some(a), Some(b)) = (child_a.text_node(), child_b.text_node()) {
                if a.text != b.text {
                    let same: usize = (a.text.as_str().chars().rev())
                        .zip(b.text.as_str().chars().rev())
                        .take_while(|(a, b)| a == b)
                        .map(|(c, _)| c.len_utf16())
                        .sum();
                    return Some((pos_a - same, pos_b - same));
                }
            }
            if child_a.child_count() > 0 || child_b.child_count() > 0 {
                if let (Some(a_content), Some(b_content)) = (child_a.content(), child_b.content()) {
                    if let Some(inner) = a_content.find_diff_end(b_content, pos_a - 1, pos_b - 1) {
                        return Some(inner);
                    }
                }
            }
            pos_a -= size;
            pos_b -= size;
        }
    }

    /// Create a new fragment containing the combined content of this fragment and the other.
    pub fn append(self, other: Self) -> Self {
        let Some(first) = other.first_child() else {
            return self;
        };
        let Some(last) = self.last_child() else {
            return other;
        };
        let joined = last.text_node().and_then(|n1| {
            let n2 = n1.same_markup(first)?;
            let text = Text::from(n1.text.as_str().to_owned() + n2.text.as_str());
            Some(S::Node::from(n1.with_text(text)))
        });

        let size = self.size + other.size;
        let mut children = Vec::from(self);
        let mut rest = other.children();
        if let Some(joined) = joined {
            children.pop();
            children.push(joined);
            rest = &rest[1..];
        }
        children.extend_from_slice(rest);
        Fragment::from_parts(children, size)
    }

    /// Cut out the sub-fragment between the two given positions. A position inside a character is
    /// rounded down to the start of that character.
    pub fn cut<R: RangeBounds<usize>>(&self, range: R) -> Self {
        let from = util::from(&range);
        let to = util::to(&range, self.size);

        if from == 0 && to == self.size {
            return self.clone();
        }

        let mut result = vec![];
        let mut size = 0;
        if to > from {
            let mut pos = 0;
            let mut i = 0;
            while pos < to {
                let child = &self.children()[i];
                let end = pos + child.node_size();
                if end > from {
                    let new_child = if pos < from || end > to {
                        if let Some(node) = child.text_node() {
                            let len = node.text.len_utf16();
                            let start = from.saturating_sub(pos);
                            let end = usize::min(len, to - pos);
                            child.cut(start..end)
                        } else {
                            let t = pos + 1;
                            let start = from.saturating_sub(t);
                            let end = usize::min(child.content_size(), to - t);
                            child.cut(start..end)
                        }
                        .into_owned()
                    } else {
                        child.clone()
                    };
                    size += new_child.node_size();
                    result.push(new_child);
                }
                pos = end;
                i += 1;
            }
        }
        Fragment::from_parts(result, size)
    }

    /// Invoke a callback for all descendant nodes between the given two positions (relative to
    /// start of this fragment). Doesn't descend into a node when the callback returns `false`.
    pub fn nodes_between<F: FnMut(&S::Node, usize, Option<&S::Node>, usize) -> bool>(
        &self,
        from: usize,
        to: usize,
        f: &mut F,
        node_start: usize,
        parent: Option<&S::Node>,
    ) {
        let mut pos = 0;
        for (index, child) in self.children().iter().enumerate() {
            let end = pos + child.node_size();
            if pos >= to {
                break;
            }
            if end > from && f(child, node_start + pos, parent, index) {
                if let Some(content) = child.content() {
                    let start = pos + 1;
                    content.nodes_between(
                        from.saturating_sub(start),
                        content.size().min(to.saturating_sub(start)),
                        f,
                        node_start + start,
                        Some(child),
                    )
                }
            }
            pos = end;
        }
    }

    /// Get all text between positions from and to. When `block_separator` is given, it will be
    /// inserted whenever a new block node is started. When `leaf_text` is given, it'll be inserted
    /// for every non-text leaf node encountered.
    pub fn text_between(
        &self,
        text: &mut String,
        mut separated: bool,
        from: usize,
        to: usize,
        block_separator: Option<&str>,
        leaf_text: Option<&str>,
    ) {
        self.nodes_between(
            from,
            to,
            &mut move |node, pos, _parent, _index| {
                if let Some(txt_node) = node.text_node() {
                    let txt = &txt_node.text;
                    let slice = util::slice_utf16(txt.as_str(), from.saturating_sub(pos), to - pos);

                    text.push_str(slice);
                    separated = block_separator.is_none();
                } else if node.is_leaf() {
                    if let Some(leaf_text) = leaf_text {
                        text.push_str(leaf_text);
                    }
                    separated = block_separator.is_none();
                } else if !separated && node.is_block() {
                    text.push_str(block_separator.unwrap_or(""));
                    separated = true
                }
                true
            },
            0,
            None,
        )
    }
    /// Create a new fragment in which the node at the given index is replaced by the given node.
    pub fn replace_child(&self, index: usize, node: S::Node) -> Cow<'_, Self> {
        let (before, rest) = self.children().split_at(index);
        let (current, after) = rest.split_first().unwrap();

        if *current == node {
            Cow::Borrowed(self)
        } else {
            let size = self.size + node.node_size() - current.node_size();
            let mut copy = Vec::with_capacity(self.child_count());
            copy.extend_from_slice(before);
            copy.push(node);
            copy.extend_from_slice(after);
            Cow::Owned(Fragment::from_parts(copy, size))
        }
    }

    /// Get the child node at the given index. Panics when the index is out of range.
    pub fn child(&self, index: usize) -> &S::Node {
        &self.children()[index]
    }

    /// Get the child node at the given index, if it exists.
    pub fn maybe_child(&self, index: usize) -> Option<&S::Node> {
        self.children().get(index)
    }

    pub(crate) fn find_index(&self, pos: usize, round: bool) -> Result<Index, IndexError> {
        let len = self.child_count();
        match pos {
            0 => Ok(Index {
                index: 0,
                offset: pos,
            }),
            p if p == self.size => Ok(Index {
                index: len,
                offset: pos,
            }),
            p if p > self.size => Err(IndexError::OutOfBounds(p)),
            p => {
                let mut cur_pos = 0;
                for (i, cur) in self.children().iter().enumerate() {
                    let end = cur_pos + cur.node_size();
                    if end >= p {
                        if (end == p) || round {
                            return Ok(Index {
                                index: i + 1,
                                offset: end,
                            });
                        } else {
                            return Ok(Index {
                                index: i,
                                offset: cur_pos,
                            });
                        }
                    }
                    cur_pos = end;
                }
                panic!("Invariant failed: self.size must be the sum of all node sizes")
            }
        }
    }
}

impl<S: Schema> Default for Fragment<S> {
    fn default() -> Self {
        Self {
            inner: None,
            size: 0,
        }
    }
}

impl<S: Schema> Serialize for Fragment<S> {
    fn serialize<Sr>(&self, serializer: Sr) -> Result<Sr::Ok, Sr::Error>
    where
        Sr: Serializer,
    {
        self.children().serialize(serializer)
    }
}

impl<S: Schema> From<Vec<S::Node>> for Fragment<S> {
    fn from(src: Vec<S::Node>) -> Fragment<S> {
        let size = src.iter().map(|x| x.node_size()).sum::<usize>();
        Fragment::from_parts(src, size)
    }
}

impl<S: Schema> From<Fragment<S>> for Vec<S::Node> {
    fn from(src: Fragment<S>) -> Vec<S::Node> {
        src.inner.map(Arc::unwrap_or_clone).unwrap_or_default()
    }
}

impl<S, A, B> From<(A, B)> for Fragment<S>
where
    S: Schema,
    A: Into<S::Node>,
    B: Into<S::Node>,
{
    fn from((a, b): (A, B)) -> Self {
        Self::from(vec![a.into(), b.into()])
    }
}

impl<N, S: 'static, A> From<(A,)> for Fragment<S>
where
    N: Node<S>,
    S: Schema<Node = N>,
    A: Into<N>,
{
    fn from((a,): (A,)) -> Self {
        Self::from(vec![a.into()])
    }
}
