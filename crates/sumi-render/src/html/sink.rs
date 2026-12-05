//! A small index-arena DOM that html5ever's tree builder writes into.
//!
//! Only the sanitizer reads it; it never leaves this module tree.

use std::borrow::Cow;
use std::cell::{Ref, RefCell};

use html5ever::interface::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{Attribute, LocalName, Namespace, ParseOpts, QualName, ns, parse_fragment};

pub(crate) type Id = usize;

#[derive(Debug)]
pub(crate) enum Data {
    Document,
    Element {
        attrs: Vec<Attribute>,
        template_contents: Option<Id>,
    },
    Text(String),
    /// Comments, processing instructions and doctypes: never rendered.
    Ignored,
}

#[derive(Debug)]
pub(crate) struct Node {
    pub(crate) parent: Option<Id>,
    pub(crate) children: Vec<Id>,
    /// Element name; empty for non-elements.
    pub(crate) name: QualName,
    pub(crate) data: Data,
}

#[derive(Debug, Default)]
pub(crate) struct Arena {
    nodes: RefCell<Vec<Node>>,
}

/// The parsed fragment: the arena and the ids of the top-level nodes.
#[derive(Debug)]
pub(crate) struct Dom {
    pub(crate) nodes: Vec<Node>,
    pub(crate) roots: Vec<Id>,
}

impl Dom {
    pub(crate) fn node(&self, id: Id) -> &Node {
        &self.nodes[id]
    }
}

fn empty_name() -> QualName {
    QualName::new(None, Namespace::from(""), LocalName::from(""))
}

/// Parses `html` as the children of a `<div>`, the way a browser parses
/// `innerHTML`, with scripting disabled.
pub(crate) fn parse(html: &str) -> Dom {
    let arena = Arena::default();
    arena.new_node(empty_name(), Data::Document);
    let context = QualName::new(None, ns!(html), LocalName::from("div"));
    let arena = parse_fragment(arena, ParseOpts::default(), context, Vec::new(), false).one(html);
    let nodes = arena.nodes.into_inner();
    // The fragment algorithm puts the result under a synthetic `<html>`
    // element, the first element child of the document.
    let roots = nodes
        .first()
        .and_then(|doc| {
            doc.children
                .iter()
                .find(|c| matches!(nodes[**c].data, Data::Element { .. }))
        })
        .map(|html| nodes[*html].children.clone())
        .unwrap_or_default();
    Dom { nodes, roots }
}

impl Arena {
    fn new_node(&self, name: QualName, data: Data) -> Id {
        let mut nodes = self.nodes.borrow_mut();
        nodes.push(Node {
            parent: None,
            children: Vec::new(),
            name,
            data,
        });
        nodes.len() - 1
    }

    fn detach(nodes: &mut [Node], id: Id) {
        if let Some(parent) = nodes[id].parent.take() {
            nodes[parent].children.retain(|c| *c != id);
        }
    }

    /// Inserts `child` into `parent` at `index`, merging adjacent text.
    fn insert(&self, parent: Id, index: usize, child: NodeOrText<Id>) {
        let mut nodes = self.nodes.borrow_mut();
        match child {
            NodeOrText::AppendText(text) => {
                if index > 0 {
                    let prev = nodes[parent].children[index - 1];
                    if let Data::Text(existing) = &mut nodes[prev].data {
                        existing.push_str(&text);
                        return;
                    }
                }
                drop(nodes);
                let id = self.new_node(empty_name(), Data::Text(text.to_string()));
                let mut nodes = self.nodes.borrow_mut();
                nodes[id].parent = Some(parent);
                nodes[parent].children.insert(index, id);
            }
            NodeOrText::AppendNode(id) => {
                Self::detach(&mut nodes, id);
                let index = index.min(nodes[parent].children.len());
                nodes[id].parent = Some(parent);
                nodes[parent].children.insert(index, id);
            }
        }
    }
}

impl TreeSink for Arena {
    type Handle = Id;
    type Output = Self;
    type ElemName<'a> = Ref<'a, QualName>;

    fn finish(self) -> Self {
        self
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> Id {
        0
    }

    fn elem_name<'a>(&'a self, target: &'a Id) -> Ref<'a, QualName> {
        Ref::map(self.nodes.borrow(), |n| &n[*target].name)
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Id {
        let template_contents = flags
            .template
            .then(|| self.new_node(empty_name(), Data::Document));
        self.new_node(
            name,
            Data::Element {
                attrs,
                template_contents,
            },
        )
    }

    fn create_comment(&self, _text: StrTendril) -> Id {
        self.new_node(empty_name(), Data::Ignored)
    }

    fn create_pi(&self, _target: StrTendril, _data: StrTendril) -> Id {
        self.new_node(empty_name(), Data::Ignored)
    }

    fn append(&self, parent: &Id, child: NodeOrText<Id>) {
        let len = self.nodes.borrow()[*parent].children.len();
        self.insert(*parent, len, child);
    }

    fn append_based_on_parent_node(&self, element: &Id, prev_element: &Id, child: NodeOrText<Id>) {
        if self.nodes.borrow()[*element].parent.is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_template_contents(&self, target: &Id) -> Id {
        match self.nodes.borrow()[*target].data {
            Data::Element {
                template_contents: Some(contents),
                ..
            } => contents,
            // The tree builder only asks for template elements; a template
            // without contents degrades to its own children.
            _ => *target,
        }
    }

    fn same_node(&self, x: &Id, y: &Id) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &Id, new_node: NodeOrText<Id>) {
        let (parent, index) = {
            let nodes = self.nodes.borrow();
            let Some(parent) = nodes[*sibling].parent else {
                return;
            };
            let index = nodes[parent]
                .children
                .iter()
                .position(|c| c == sibling)
                .unwrap_or(nodes[parent].children.len());
            (parent, index)
        };
        // Moving a node that sits before `sibling` in the same parent shifts
        // the index by one.
        let index = match &new_node {
            NodeOrText::AppendNode(id) => {
                let nodes = self.nodes.borrow();
                match nodes[*id].parent {
                    Some(p) if p == parent => {
                        let old = nodes[p].children.iter().position(|c| c == id);
                        if old.is_some_and(|o| o < index) {
                            index - 1
                        } else {
                            index
                        }
                    }
                    _ => index,
                }
            }
            NodeOrText::AppendText(_) => index,
        };
        self.insert(parent, index, new_node);
    }

    fn add_attrs_if_missing(&self, target: &Id, attrs: Vec<Attribute>) {
        if let Data::Element {
            attrs: existing, ..
        } = &mut self.nodes.borrow_mut()[*target].data
        {
            for attr in attrs {
                if !existing.iter().any(|e| e.name == attr.name) {
                    existing.push(attr);
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &Id) {
        Self::detach(&mut self.nodes.borrow_mut(), *target);
    }

    fn reparent_children(&self, node: &Id, new_parent: &Id) {
        let mut nodes = self.nodes.borrow_mut();
        let children = std::mem::take(&mut nodes[*node].children);
        for child in &children {
            nodes[*child].parent = Some(*new_parent);
        }
        nodes[*new_parent].children.extend(children);
    }
}
