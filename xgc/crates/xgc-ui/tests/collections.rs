use xgc_ui::input::{DesktopClipboard, Key, NamedKey, Stroke};
use xgc_ui::{layout::Theme, Group, Outline, Table, TableRow, TextBox, WidgetId, WidgetTree};

fn arrange(t: &mut WidgetTree) {
    t.layout([350, 245], 1., Theme::default(), &mut |_, _| [40., 16.])
        .unwrap();
}
fn activate(t: &mut WidgetTree, id: WidgetId) {
    t.focus(Some(id)).unwrap();
    assert!(t.key(
        Stroke {
            key: Key::Named(NamedKey::Enter),
            text: None,
            repeat: false,
            pressed: true,
            modifiers: Default::default()
        },
        &mut DesktopClipboard::default()
    ));
}

#[test]
fn tree_reclaims_children_and_remembers_nested_folds() {
    let mut t = WidgetTree::new();
    let parent = t.root();
    for bad in [vec![(1, 1)], vec![(1, 0), (2, 2)], vec![(1, 0), (1, 1)]] {
        assert!(Outline::mount(&mut t, parent, 105., bad).is_err());
        assert!(t.children(parent).unwrap().is_empty());
    }
    let mut rows =
        Outline::mount(&mut t, parent, 105., vec![(1, 0), (2, 1), (3, 2), (4, 0)]).unwrap();
    let sync = |t: &mut WidgetTree, rows: &mut Outline<i32>| {
        rows.sync(t, &mut |_, _| [40., 16.], |k| k.to_string())
            .unwrap()
    };
    arrange(&mut t);
    sync(&mut t, &mut rows);
    let second = rows.list().row(2).unwrap();
    let first = rows.list().row(1).unwrap();
    activate(&mut t, second);
    sync(&mut t, &mut rows);
    assert_eq!(rows.list().selected(), Some(2));
    assert_eq!(rows.list().keys(), [1, 2, 4]);
    activate(&mut t, first);
    sync(&mut t, &mut rows);
    assert_eq!(rows.list().keys(), [1, 4]);
    assert!(t.geometry(second).is_none());
    activate(&mut t, first);
    sync(&mut t, &mut rows);
    assert_eq!(rows.list().keys(), [1, 2, 4]);
    assert_ne!(rows.list().row(2), Some(second));
    rows.expand_all(&mut t, true).unwrap();
    sync(&mut t, &mut rows);
    assert_eq!(rows.list().keys(), [1, 2, 3, 4]);
}

#[test]
fn group_releases_hidden_edits() {
    let mut t = WidgetTree::new();
    let parent = t.root();
    let g = Group::mount(&mut t, parent, "Transform", Default::default()).unwrap();
    let id = t.mount(g.body, TextBox::default()).unwrap();
    arrange(&mut t);
    t.begin_edit(id, "draft".into()).unwrap();
    t.write(
        g.header,
        &xgc_reflect::FieldPath::parse("row.expanded").unwrap(),
        xgc_reflect::Value::Bool(false),
    )
    .unwrap();
    g.sync(&mut t).unwrap();
    arrange(&mut t);
    assert_eq!(t.focused(), None);
    assert!(t.draft().is_none());
    assert_eq!(t.geometry(id).unwrap().visible.size()[1], 0);
}

#[test]
fn numeric_sort_keeps_selected_identity() {
    let mut t = WidgetTree::new();
    let parent = t.root();
    let mut table = Table::mount(&mut t, parent, 150., &[("Name", 80.)], "Count").unwrap();
    let sync = |t: &mut WidgetTree, table: &mut Table<i32>| {
        table
            .order(vec![20, 4, 11], |column, a, b| {
                assert_eq!(column, 1);
                a.cmp(&b)
            })
            .unwrap();
        table
            .list
            .sync(t, &mut |_, _| [40., 16.], |k| TableRow {
                cells: vec!["Pillar".into(), k.to_string()],
            })
            .unwrap();
    };
    arrange(&mut t);
    sync(&mut t, &mut table);
    let header = table.headers()[1];
    let row = table.list.row(20).unwrap();
    activate(&mut t, row);
    sync(&mut t, &mut table);
    for order in [[4, 11, 20], [20, 11, 4]] {
        activate(&mut t, header);
        sync(&mut t, &mut table);
        assert_eq!(table.list.keys(), order);
        assert_eq!(table.list.selected(), Some(20));
        assert_eq!(table.list.row(20), Some(row));
    }
}
