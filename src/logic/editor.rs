//! An editable view of a [`Program`] shaped for a tree control: a flat list of items in
//! display (pre-)order, each with a stable id and its parent's id.
//!
//! An `If` node always has exactly two child items, its "Then" and "Else" branches,
//! so nodes can be added to either branch. The root sequence and the branches cannot
//! be deleted.

use super::model::{Node, Program};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Branch {
    Then,
    Else,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A program node. Its child lists are kept empty here; children are items.
    Node(Node),
    /// One branch of the parent `IfElse` item.
    Branch(Branch),
}

#[derive(Clone, Debug)]
pub struct EditorItem {
    pub id: usize,
    pub parent: Option<usize>,
    pub item: Item,
}

#[derive(Clone, Debug)]
pub struct Editor {
    pub name: String,
    items: Vec<EditorItem>,
    next_id: usize,
}

impl Default for Editor {
    fn default() -> Self {
        Self::from_program(&Program::default())
    }
}

/// The node with its child lists emptied.
fn shallow(node: &Node) -> Node {
    let mut node = node.clone();
    match &mut node {
        Node::Sequence { children, .. } | Node::Repeat { children, .. } => children.clear(),
        Node::IfElse {
            then_branch,
            else_branch,
            ..
        } => {
            then_branch.clear();
            else_branch.clear();
        }
        Node::ClickImage { .. } | Node::Wait { .. } => {}
    }
    node
}

impl Editor {
    pub fn from_program(program: &Program) -> Self {
        let mut editor = Self {
            name: program.name.clone(),
            items: Vec::new(),
            next_id: 1,
        };
        // The root is always a sequence, so there is somewhere to add nodes.
        let root = match &program.root {
            root @ Node::Sequence { .. } => root.clone(),
            other => Node::Sequence {
                name: "Main".to_owned(),
                children: vec![other.clone()],
            },
        };
        editor.push_tree(&root, None);
        editor
    }

    fn push(&mut self, parent: Option<usize>, item: Item) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(EditorItem { id, parent, item });
        id
    }

    fn push_tree(&mut self, node: &Node, parent: Option<usize>) -> usize {
        let id = self.push(parent, Item::Node(shallow(node)));
        match node {
            Node::Sequence { children, .. } | Node::Repeat { children, .. } => {
                for child in children {
                    self.push_tree(child, Some(id));
                }
            }
            Node::IfElse {
                then_branch,
                else_branch,
                ..
            } => {
                for (branch, nodes) in [(Branch::Then, then_branch), (Branch::Else, else_branch)] {
                    let branch_id = self.push(Some(id), Item::Branch(branch));
                    for child in nodes {
                        self.push_tree(child, Some(branch_id));
                    }
                }
            }
            Node::ClickImage { .. } | Node::Wait { .. } => {}
        }
        id
    }

    pub fn to_program(&self) -> Program {
        Program {
            name: self.name.clone(),
            root: self.build(self.root_id()),
        }
    }

    fn build(&self, id: usize) -> Node {
        let Some(Item::Node(node)) = self.get(id).map(|item| &item.item) else {
            unreachable!("build is only called on node items");
        };
        let mut node = node.clone();
        let nodes_under = |parent: usize| -> Vec<Node> {
            self.children(parent)
                .filter(|child| matches!(child.item, Item::Node(_)))
                .map(|child| self.build(child.id))
                .collect()
        };
        match &mut node {
            Node::Sequence { children, .. } | Node::Repeat { children, .. } => {
                *children = nodes_under(id);
            }
            Node::IfElse {
                then_branch,
                else_branch,
                ..
            } => {
                for child in self.children(id) {
                    match child.item {
                        Item::Branch(Branch::Then) => *then_branch = nodes_under(child.id),
                        Item::Branch(Branch::Else) => *else_branch = nodes_under(child.id),
                        Item::Node(_) => {}
                    }
                }
            }
            Node::ClickImage { .. } | Node::Wait { .. } => {}
        }
        node
    }

    /// All items in display order (every parent comes before its children).
    pub fn items(&self) -> &[EditorItem] {
        &self.items
    }

    pub fn root_id(&self) -> usize {
        self.items[0].id
    }

    pub fn get(&self, id: usize) -> Option<&EditorItem> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn node_mut(&mut self, id: usize) -> Option<&mut Node> {
        match self.items.iter_mut().find(|item| item.id == id) {
            Some(EditorItem {
                item: Item::Node(node),
                ..
            }) => Some(node),
            _ => None,
        }
    }

    pub fn children(&self, parent: usize) -> impl Iterator<Item = &EditorItem> {
        self.items
            .iter()
            .filter(move |item| item.parent == Some(parent))
    }

    pub fn label(&self, id: usize) -> String {
        match self.get(id).map(|item| &item.item) {
            Some(Item::Node(node)) => node.label(),
            Some(Item::Branch(Branch::Then)) => "Then".to_owned(),
            Some(Item::Branch(Branch::Else)) => "Else".to_owned(),
            None => String::new(),
        }
    }

    /// Index just past `id` and all of its descendants.
    fn subtree_end(&self, id: usize) -> usize {
        let start = self
            .items
            .iter()
            .position(|item| item.id == id)
            .expect("item exists");
        let mut end = start + 1;
        while end < self.items.len() && self.is_descendant(self.items[end].id, id) {
            end += 1;
        }
        end
    }

    fn is_descendant(&self, mut id: usize, ancestor: usize) -> bool {
        while let Some(parent) = self.get(id).and_then(|item| item.parent) {
            if parent == ancestor {
                return true;
            }
            id = parent;
        }
        false
    }

    /// Adds `node` relative to the selected item and returns the new item's id:
    /// into a sequence, loop or branch (as its last child); into the "Then" branch of a
    /// selected `If`; after a selected action, as its sibling; into the root when
    /// nothing is selected.
    pub fn insert(&mut self, selected: Option<usize>, node: Node) -> usize {
        let selected = selected
            .filter(|&id| self.get(id).is_some())
            .unwrap_or_else(|| self.root_id());
        let (parent, index) = match &self.get(selected).expect("checked").item {
            Item::Node(Node::IfElse { .. }) => {
                let then_id = self
                    .children(selected)
                    .find(|child| child.item == Item::Branch(Branch::Then))
                    .map(|child| child.id)
                    .expect("an If always has a Then branch");
                (then_id, self.subtree_end(then_id))
            }
            Item::Node(Node::ClickImage { .. } | Node::Wait { .. }) => {
                let parent = self
                    .get(selected)
                    .and_then(|item| item.parent)
                    .expect("not root");
                (parent, self.subtree_end(selected))
            }
            Item::Node(_) | Item::Branch(_) => (selected, self.subtree_end(selected)),
        };
        // Build the new subtree at the end, then move it into place.
        let first_new = self.items.len();
        let id = self.push_tree(&node, Some(parent));
        let new_items: Vec<EditorItem> = self.items.drain(first_new..).collect();
        self.items.splice(index..index, new_items);
        id
    }

    /// Deletes an item and everything under it. The root and the branches of an `If`
    /// cannot be deleted.
    pub fn delete(&mut self, id: usize) -> Result<(), &'static str> {
        match self.get(id) {
            None => Err("Nothing selected."),
            Some(item) if item.parent.is_none() => Err("The main sequence cannot be deleted."),
            Some(EditorItem {
                item: Item::Branch(_),
                ..
            }) => Err("Then/Else belong to their If. Delete the If instead."),
            Some(_) => {
                let start = self
                    .items
                    .iter()
                    .position(|item| item.id == id)
                    .expect("exists");
                let end = self.subtree_end(id);
                self.items.drain(start..end);
                Ok(())
            }
        }
    }

    /// Swaps an item with its previous (`up`) or next sibling. Returns false if it
    /// cannot move.
    pub fn move_item(&mut self, id: usize, up: bool) -> bool {
        let Some(item) = self.get(id) else {
            return false;
        };
        let Some(parent) = item.parent else {
            return false;
        };
        if matches!(item.item, Item::Branch(_)) {
            return false;
        }
        let siblings: Vec<usize> = self.children(parent).map(|child| child.id).collect();
        let position = siblings
            .iter()
            .position(|&sibling| sibling == id)
            .expect("is a child");
        let other = if up {
            position.checked_sub(1)
        } else {
            Some(position + 1).filter(|&next| next < siblings.len())
        };
        let Some(other) = other.map(|index| siblings[index]) else {
            return false;
        };
        // Move the later of the two subtrees in front of the earlier one.
        let (first, second) = if up { (other, id) } else { (id, other) };
        let first_start = self
            .items
            .iter()
            .position(|item| item.id == first)
            .expect("exists");
        let second_start = self
            .items
            .iter()
            .position(|item| item.id == second)
            .expect("exists");
        let second_end = self.subtree_end(second);
        let moved: Vec<EditorItem> = self.items.drain(second_start..second_end).collect();
        self.items.splice(first_start..first_start, moved);
        true
    }
}
