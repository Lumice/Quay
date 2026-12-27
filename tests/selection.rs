use depot_workbench::{
    archive::{Archive, Depot, File},
    catalog::{Action, Catalog, Query},
};

fn catalog() -> Catalog {
    let depots = ["Windows", "Linux", "Any"]
        .into_iter()
        .enumerate()
        .map(|(i, platform)| Depot {
            id: i as u32 + 10,
            platform,
            redist: i == 2,
            files: (0..5)
                .map(|j| File {
                    path: format!("d{i}/file{j}"),
                    size: 1,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        })
        .collect();
    Catalog::new(
        Archive {
            depots,
            ..Default::default()
        },
        "Windows".into(),
    )
}
fn action(kind: &str, id: usize) -> Action {
    Action {
        kind: kind.into(),
        id,
        ..Default::default()
    }
}
#[test]
fn filters_keep_any_and_hidden_checks() {
    let mut c = catalog();
    let a = c.change(Query::default(), Action::default());
    assert_eq!(a["count"], 10);
    assert_eq!(c.selected().len(), 10);
    let q = || Query {
        platform: "All".into(),
        search: "file2".into(),
        ..Default::default()
    };
    assert_eq!(c.change(q(), Action::default())["matched"], 3);
    assert_eq!(c.change(q(), action("visible", 0))["count"], 12);
    assert_eq!(
        c.change(
            Query {
                only: true,
                ..Default::default()
            },
            Action::default()
        )["matched"],
        12
    );
    assert_eq!(
        c.change(
            Query {
                skip: true,
                ..Default::default()
            },
            action("skip", 0)
        )["count"],
        8
    );
    assert!(c.selected().iter().all(|i| i.depot != 12));
}
#[test]
fn range_control_and_space() {
    let mut c = catalog();
    c.change(Query::default(), Action::default());
    c.change(Query::default(), action("highlight", 1));
    c.change(
        Query::default(),
        Action {
            shift: true,
            ..action("highlight", 3)
        },
    );
    c.change(
        Query::default(),
        Action {
            ctrl: true,
            ..action("highlight", 2)
        },
    );
    assert_eq!(c.change(Query::default(), action("space", 0))["count"], 8);
    let rows = c.page(1, 3);
    assert_eq!(rows[0]["checked"], false);
    assert_eq!(rows[1]["checked"], true);
    assert_eq!(rows[2]["checked"], false);
    assert_eq!(
        c.change(
            Query::default(),
            Action {
                value: true,
                ..action("toggle", 1)
            }
        )["count"],
        10
    );
}

#[test]
fn shift_checkbox_uses_previous_value_and_current_filter() {
    let mut c = catalog();
    let filtered = || Query {
        search: "file2".into(),
        ..Default::default()
    };
    c.change(filtered(), Action::default());
    c.change(filtered(), action("toggle", 2));
    let end = Action {
        shift: true,
        ..action("toggle", 12)
    };
    assert_eq!(c.change(filtered(), end)["count"], 8);
    assert_eq!(c.page(0, 2)[1]["checked"], false);
    c.change(
        filtered(),
        Action {
            value: true,
            ..action("toggle", 12)
        },
    );
    let r = c.change(
        filtered(),
        Action {
            shift: true,
            ..action("toggle", 2)
        },
    );
    assert_eq!(r["count"], 10);
}

#[test]
fn drag_group_and_only_these_select_exact_download_set() {
    let mut c = catalog();
    c.change(Query::default(), Action::default());
    let drag: Action = serde_json::from_str(r#"{"kind":"highlight","from":6,"id":2}"#).unwrap();
    assert_eq!(c.change(Query::default(), drag)["highlighted"], 5);
    c.change(
        Query::default(),
        Action {
            ctrl: true,
            ..action("highlight", 4)
        },
    );
    let group = action("group", 0);
    assert_eq!(c.change(Query::default(), group)["count"], 6);
    let r = c.change(Query::default(), action("exclusive", 0));
    assert_eq!(r["count"], 4);
    assert_eq!(
        c.selected().iter().map(|i| i.index).collect::<Vec<_>>(),
        [2, 3, 10, 11]
    );
    assert_eq!(
        c.change(Query::default(), Action::default())["highlighted"],
        0
    );
    assert_eq!(
        c.change(Query::default(), action("exclusive", 0))["count"],
        4
    );
}

#[test]
fn group_selection_spans_pages_and_excludes_filtered_out_files() {
    let mut c = catalog();
    let filtered = || Query {
        search: "file1".into(),
        ..Default::default()
    };
    c.change(filtered(), Action::default());
    c.change(filtered(), action("all", 0));
    assert_eq!(c.change(filtered(), action("exclusive", 0))["count"], 2);
    assert_eq!(
        c.selected().iter().map(|i| i.index).collect::<Vec<_>>(),
        [1, 11]
    );
}

#[test]
fn drag_across_virtual_pages_includes_unrendered_rows() {
    let depot = Depot {
        platform: "Any",
        files: (0..600)
            .map(|i| File {
                path: format!("file{i:03}"),
                size: 1,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let mut c = Catalog::new(
        Archive {
            depots: vec![depot],
            ..Default::default()
        },
        "All".into(),
    );
    c.change(Query::default(), Action::default());
    let a = Action {
        from: Some(2),
        ..action("highlight", 524)
    };
    assert_eq!(c.change(Query::default(), a)["highlighted"], 523);
    assert_eq!(c.page(300, 10)[0]["highlight"], true);
    assert_eq!(
        c.change(Query::default(), action("exclusive", 0))["count"],
        523
    );
    assert_eq!(c.selected()[522].index, 524);
}

#[test]
fn language_choice_replaces_only_the_colliding_row() {
    let mut a = Archive::default();
    for (i, lang) in [None, Some("english"), Some("german")]
        .into_iter()
        .enumerate()
    {
        let mut d = Depot {
            id: 100 + i as u32,
            language: lang.map(String::from),
            platform: "Windows",
            ..Default::default()
        };
        d.files.push(File {
            path: "data/language.txt".into(),
            size: 2,
            hash: vec![if i == 2 { 2 } else { 1 }; 20],
            ..Default::default()
        });
        if i == 0 {
            d.files.push(File {
                path: "data/content".into(),
                size: 10,
                hash: vec![8; 20],
                ..Default::default()
            });
        }
        a.depots.push(d);
    }
    let mut c = Catalog::new(a, "All".into());
    let v = c.change(Query::default(), Action::default());
    assert_eq!(v["bytes"], 12);
    let next = c.change(
        Query::default(),
        Action {
            value: true,
            ..action("depot", 2)
        },
    );
    assert!(next["conflict"].is_null());
    assert_eq!(next["bytes"], 12);
    assert_eq!(
        c.selected().iter().map(|i| i.depot).collect::<Vec<_>>(),
        [100, 102]
    );
}
