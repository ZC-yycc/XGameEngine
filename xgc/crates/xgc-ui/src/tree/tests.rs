use super::*;
use crate::{Button, NumberBox};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn updated_ids(tree: &mut WidgetTree) -> Vec<WidgetId> {
    tree.take_updates()
        .into_iter()
        .map(|update| update.widget)
        .collect()
}

fn path(name: &str) -> FieldPath {
    FieldPath::parse(name).unwrap()
}

#[test]
fn typed_instances_share_descriptions_and_keep_values_separate() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    assert_eq!(tree.parent(root).unwrap(), None);
    assert_eq!(updated_ids(&mut tree), [root]);
    let a = tree.mount(root, Button::new("Save")).unwrap();
    let b = tree.mount(root, Button::new("Open")).unwrap();
    assert_eq!(tree.children(root).unwrap(), [a, b]);
    assert_eq!(tree.parent(b).unwrap(), Some(root));
    assert!(std::ptr::eq(
        tree.schema(a).unwrap(),
        tree.schema(b).unwrap()
    ));
    assert_eq!(tree.schema(root).unwrap().name, "container");
    assert_eq!(tree.methods(a).unwrap()[0].name, "set_enabled");
    assert!(tree.get::<NumberBox>(a).is_none());
    tree.take_updates();
    let label = path("button.label");
    assert!(tree
        .write(a, &label, Value::String("Apply".into()))
        .unwrap());
    assert_eq!(tree.read(a, &label).unwrap(), Value::String("Apply".into()));
    assert_eq!(tree.get::<Button>(b).unwrap(), &Button::new("Open"));
    assert_eq!(updated_ids(&mut tree), [a]);
    let gap = path("container.gap");
    assert!(tree.write(root, &gap, Value::F64(6.)).unwrap());
    assert_eq!(tree.get::<Container>(root).unwrap().gap, 6.);
    assert_eq!(updated_ids(&mut tree), [root]);
    assert!(tree.write(root, &gap, Value::F64(-1.)).is_err());
    assert!(tree.write(a, &gap, Value::F64(1.)).is_err());
    assert_eq!(tree.read(root, &gap).unwrap(), Value::F64(6.));
    assert!(tree.take_updates().is_empty());
}

#[test]
fn behaviors_follow_the_instance_and_only_updates_are_coalesced() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let panel = tree.mount(root, Container::default()).unwrap();
    let id = tree.mount(root, Button::new("Save")).unwrap();
    tree.take_updates();
    let events = Rc::new(RefCell::new(Vec::new()));
    for listener in [1, 2] {
        let log = events.clone();
        tree.on_change(id, move |source, change| {
            assert_eq!(source, id);
            let event = match change {
                Change::Moved => "move",
                Change::Property(p) if *p == path("button.label") => "label",
                Change::Method("set_enabled") => "enabled",
                _ => panic!("意外的变化 {change:?}"),
            };
            log.borrow_mut().push((listener, event));
        })
        .unwrap();
    }
    tree.move_to(id, panel, 0).unwrap();
    let label = path("button.label");
    assert!(tree
        .write(id, &label, Value::String("Apply".into()))
        .unwrap());
    assert!(!tree
        .write(id, &label, Value::String("Apply".into()))
        .unwrap());
    for _ in 0..2 {
        tree.invoke(id, "set_enabled", &[Value::Bool(false)])
            .unwrap();
    }
    assert!(!tree.get::<Button>(id).unwrap().enabled);
    assert_eq!(
        *events.borrow(),
        [
            (1, "move"),
            (2, "move"),
            (1, "label"),
            (2, "label"),
            (1, "enabled"),
            (2, "enabled")
        ]
    );
    assert_eq!(updated_ids(&mut tree), [root, panel, id]);
    assert!(tree.take_updates().is_empty());
    tree.destroy(panel).unwrap();
    assert_eq!(Rc::strong_count(&events), 1);
    assert_eq!(updated_ids(&mut tree), [root]);
}

#[test]
fn rejected_number_changes_are_atomic_and_silent() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let id = tree.mount(root, NumberBox::default()).unwrap();
    tree.take_updates();
    let changes = Rc::new(Cell::new(0));
    let count = changes.clone();
    tree.on_change(id, move |_, _| count.set(count.get() + 1))
        .unwrap();
    assert!(tree
        .mount(
            root,
            NumberBox {
                min: 1.,
                ..Default::default()
            }
        )
        .is_err());
    assert!(tree
        .mount(
            root,
            NumberBox {
                max: f64::INFINITY,
                ..Default::default()
            }
        )
        .is_err());
    assert_eq!(tree.children(root).unwrap(), [id]);
    for (key, value) in [
        ("number.step", 0.),
        ("number.step", -1.),
        ("number.min", 1.),
        ("number.max", -1.),
        ("number.value", 101.),
        ("number.value", f64::NAN),
    ] {
        assert!(
            tree.write(id, &path(key), Value::F64(value)).is_err(),
            "{key}"
        );
    }
    assert!(tree.invoke(id, "decrement", &[]).is_err());
    assert!(tree.invoke(id, "increment", &[Value::Bool(true)]).is_err());
    assert_eq!(tree.get::<NumberBox>(id), Some(&NumberBox::default()));
    assert_eq!(changes.get(), 0);
    assert!(tree.take_updates().is_empty());
    assert!(tree.write(id, &path("number.max"), Value::F64(1.)).unwrap());
    assert_eq!(
        tree.invoke(id, "increment", &[]).unwrap(),
        Some(Value::F64(1.))
    );
    assert_eq!(updated_ids(&mut tree), [id]);
    assert!(tree.invoke(id, "increment", &[]).is_err());
    assert_eq!(tree.get::<NumberBox>(id).unwrap().value, 1.);
    assert_eq!(changes.get(), 2);
    assert!(tree.take_updates().is_empty());
}

#[test]
fn reorder_and_reparent_keep_the_subtree_and_notify_both_parents() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let a = tree.mount(root, Container::default()).unwrap();
    let b = tree.mount(root, Container::default()).unwrap();
    let child = tree.mount(a, Button::new("Open")).unwrap();
    let tail = tree.mount(b, NumberBox::default()).unwrap();
    tree.take_updates();
    let parents = Rc::new(RefCell::new(Vec::new()));
    for parent in [root, b] {
        let log = parents.clone();
        tree.on_change(parent, move |id, change| {
            if matches!(change, Change::Children) {
                log.borrow_mut().push(id);
            }
        })
        .unwrap();
    }
    assert!(tree.move_to(a, root, 1).unwrap());
    assert_eq!(tree.children(root).unwrap(), [b, a]);
    assert!(tree.move_to(a, b, 0).unwrap());
    assert_eq!(tree.children(root).unwrap(), [b]);
    assert_eq!(tree.children(b).unwrap(), [a, tail]);
    assert_eq!(tree.parent(a).unwrap(), Some(b));
    assert_eq!(tree.parent(child).unwrap(), Some(a));
    assert_eq!(tree.children(a).unwrap(), [child]);
    assert_eq!(tree.get::<Button>(child), Some(&Button::new("Open")));
    assert_eq!(*parents.borrow(), [root, root, b]);
    assert_eq!(updated_ids(&mut tree), [root, a, b]);
}

#[test]
fn invalid_structure_edits_preserve_all_edges() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let outer = tree.mount(root, Container::default()).unwrap();
    let inner = tree.mount(outer, Container::default()).unwrap();
    let leaf = tree.mount(inner, Button::default()).unwrap();
    tree.take_updates();
    assert!(tree.destroy(root).is_err());
    assert!(tree.mount(leaf, Button::default()).is_err());
    for (id, parent, index) in [
        (root, inner, 0),
        (inner, inner, 0),
        (outer, inner, 0),
        (outer, leaf, 0),
        (leaf, inner, 1),
        (leaf, root, 2),
    ] {
        assert!(tree.move_to(id, parent, index).is_err());
    }
    assert!(!tree.move_to(leaf, inner, 0).unwrap());
    for (parent, id) in [(root, outer), (outer, inner), (inner, leaf)] {
        assert_eq!(tree.children(parent).unwrap(), [id]);
        assert_eq!(tree.parent(id).unwrap(), Some(parent));
    }
    assert!(tree.take_updates().is_empty());
}

#[test]
fn recycled_and_foreign_handles_cannot_access_the_new_occupant() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let outer = tree.mount(root, Container::default()).unwrap();
    let old = tree.mount(outer, Button::default()).unwrap();
    tree.destroy(outer).unwrap();
    assert!(tree.get::<Container>(outer).is_none());
    let live = tree.mount(root, Button::new("New")).unwrap();
    assert_eq!(old.slot, live.slot);
    assert_ne!(old.generation, live.generation);
    assert_eq!(updated_ids(&mut tree), [root, live]);
    let mut other = WidgetTree::new();
    let foreign = other.mount(other.root(), Container::default()).unwrap();
    assert_eq!(
        (foreign.slot, foreign.generation),
        (outer.slot, outer.generation)
    );
    assert_ne!(foreign, outer);
    for id in [old, outer, foreign, other.root()] {
        let label = path("button.label");
        assert!(tree.schema(id).is_err());
        assert!(tree.methods(id).is_err());
        assert!(tree.read(id, &label).is_err());
        assert!(tree.write(id, &label, Value::String("Old".into())).is_err());
        assert!(tree
            .invoke(id, "set_enabled", &[Value::Bool(false)])
            .is_err());
        assert!(tree.on_change(id, |_, _| unreachable!()).is_err());
        assert!(tree.mount(id, Button::default()).is_err());
        assert!(tree.move_to(live, id, 0).is_err());
        assert!(tree.move_to(id, root, 0).is_err());
        assert!(tree.destroy(id).is_err());
    }
    assert_eq!(tree.children(root).unwrap(), [live]);
    assert_eq!(tree.get::<Button>(live), Some(&Button::new("New")));
    assert!(tree.take_updates().is_empty());
}

#[test]
fn an_exhausted_slot_never_wraps() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let first = tree.mount(root, Button::default()).unwrap();
    tree.destroy(first).unwrap();
    tree.slots[first.slot as usize].generation = u32::MAX;
    let last = tree.mount(root, Button::default()).unwrap();
    assert_eq!(last.slot, first.slot);
    tree.destroy(last).unwrap();
    let live = tree.mount(root, Button::default()).unwrap();
    assert_ne!(live.slot, first.slot);
    assert!(tree.schema(first).is_err());
    assert!(tree.schema(last).is_err());
    assert_eq!(updated_ids(&mut tree), [root, live]);
}

#[test]
fn deep_destruction_discards_pending_descendants() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let top = tree.mount(root, Container::default()).unwrap();
    let mut bottom = top;
    for _ in 0..4096 {
        bottom = tree.mount(bottom, Container::default()).unwrap();
    }
    tree.destroy(top).unwrap();
    assert!(tree.children(root).unwrap().is_empty());
    assert!(tree.parent(bottom).is_err());
    assert_eq!(updated_ids(&mut tree), [root]);
}
