use depot_workbench::{
    archive::{self, File},
    catalog::{Action, Catalog, Query},
    queue::Entry,
};
use prost::Message;
use std::{io::Write, path::Path};

const BUNDLE: &str = "DLCs/preorder/dlc-preorder-art_assets_all.bundle";

fn fixture(dir: &Path, variants: &[(u32, &str, u8)], labelled: bool) -> archive::Archive {
    let source = dir.join("fixture.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&source).unwrap());
    let opt = zip::write::SimpleFileOptions::default();
    let mut lua = "-- MAIN APP\naddappid(100) -- Example\n".to_string();
    // DLC order deliberately differs from the base game.
    let main = [
        (101, "game.sh", 1),
        (102, "game.exe", 2),
        (103, "Game.app/Contents/game", 3),
    ];
    for &(id, path, byte) in main.iter().chain(variants) {
        if id == 201 {
            lua.push_str("-- DLCS WITH DEPOTS\n-- Example Bonus (AppID: 200)\naddappid(200)\n")
        }
        let label = match (labelled, id) {
            (true, 201) => "Bonus (Linux)".into(),
            (true, 202) => "Bonus (macOS)".into(),
            (true, 203) => "Bonus (Windows)".into(),
            _ => format!("Depot {id}"),
        };
        lua += &format!("addappid({id}, 1, \"{}\") -- {label}\n", "01".repeat(32));
        let f = File {
            path: path.into(),
            size: 1,
            hash: vec![byte; 20],
            ..Default::default()
        };
        let mut payload = vec![10];
        f.encode_length_delimited(&mut payload).unwrap();
        let mut meta = vec![8];
        prost::encoding::encode_varint(id as u64, &mut meta);
        zip.start_file(format!("{id}_1.manifest"), opt).unwrap();
        for (magic, data) in [(0x71F617D0u32, payload), (0x1F4812BE, meta)] {
            zip.write_all(&magic.to_le_bytes()).unwrap();
            zip.write_all(&(data.len() as u32).to_le_bytes()).unwrap();
            zip.write_all(&data).unwrap();
        }
    }
    zip.start_file("fixture.lua", opt).unwrap();
    zip.write_all(lua.as_bytes()).unwrap();
    zip.finish().unwrap();
    archive::read(&source).unwrap()
}
fn variants(dir: &Path) -> archive::Archive {
    fixture(
        dir,
        &[(201, BUNDLE, 1), (202, BUNDLE, 2), (203, BUNDLE, 3)],
        true,
    )
}

#[test]
fn explicit_dlc_platforms_override_base_order() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = Catalog::new(variants(tmp.path()), "Linux".into());
    for (platform, id) in [("Windows", 203), ("macOS", 202), ("Linux", 201)] {
        let view = c.change(
            Query {
                platform: platform.into(),
                ..Default::default()
            },
            Action::default(),
        );
        assert_eq!(view["count"], 2);
        assert_eq!(view["bytes"], 2);
        assert_eq!(view["depots"][1]["id"], id);
        assert_eq!(view["depots"][1]["inferred"], true);
        assert_eq!(c.selected()[1].depot, id);
    }
}
#[test]
fn ambiguous_groups_stay_neutral() {
    let tmp = tempfile::tempdir().unwrap();
    for group in [
        vec![(201, BUNDLE, 1), (202, BUNDLE, 2), (203, BUNDLE, 3)],
        vec![(201, BUNDLE, 1), (202, BUNDLE, 2)],
        vec![(201, BUNDLE, 1), (202, BUNDLE, 2), (203, "other.bundle", 3)],
        vec![(201, BUNDLE, 1), (202, BUNDLE, 1), (203, BUNDLE, 1)],
        vec![(201, BUNDLE, 1), (202, BUNDLE, 2), (204, BUNDLE, 3)],
    ] {
        let a = fixture(tmp.path(), &group, false);
        assert!(a.depots[3..].iter().all(|d| d.platform == "Any"));
    }
}
#[test]
fn old_linux_queue_keeps_only_already_selected_linux_copies() {
    let tmp = tempfile::tempdir().unwrap();
    let mut a = variants(tmp.path());
    for d in &mut a.depots[3..] {
        d.platform = "Any";
        d.inferred = false;
    }
    let c = Catalog::new(a, "Linux".into());
    // Simulate the old serialized entry, including every formerly neutral variant.
    let old = serde_json::json!({"id":1,"source":tmp.path().join("fixture.zip"),"name":"Example","dest":tmp.path(),"cdn":"","https":false,"platform":"Linux","bytes":4,"indices":[0,3,4,5],"fingerprint":c.fingerprint()});
    let job: Entry = serde_json::from_value(old.clone()).unwrap();
    let items = job.reopen().unwrap().selected();
    assert_eq!(
        items.iter().map(|it| it.depot).collect::<Vec<_>>(),
        [101, 201]
    );
    let mut partial = old;
    partial["indices"] = serde_json::json!([0, 4]);
    assert!(serde_json::from_value::<Entry>(partial)
        .unwrap()
        .reopen()
        .is_err());
}
#[test]
fn all_platforms_cannot_queue_different_contents_for_the_same_path() {
    let tmp = tempfile::tempdir().unwrap();
    let c = Catalog::new(variants(tmp.path()), "All".into());
    let err = Entry::capture(
        &c,
        tmp.path().join("fixture.zip"),
        tmp.path().into(),
        String::new(),
        false,
    )
    .err()
    .unwrap()
    .to_string();
    assert!(
        err.contains("201") && err.contains("202") && err.contains(BUNDLE),
        "{err}"
    );
}

#[test]
fn unknown_depots_offer_a_choice_without_assuming_the_order() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = Catalog::new(
        fixture(
            tmp.path(),
            &[(201, BUNDLE, 1), (202, BUNDLE, 2), (203, BUNDLE, 3)],
            false,
        ),
        "Linux".into(),
    );
    let v = c.change(Query::default(), Action::default());
    assert_eq!(v["conflict"]["choices"].as_array().unwrap().len(), 3);
    let v = c.change(
        Query::default(),
        Action {
            kind: "prefer".into(),
            id: 4,
            ..Default::default()
        },
    );
    assert!(v["conflict"].is_null());
    let job = Entry::capture(
        &c,
        tmp.path().join("fixture.zip"),
        tmp.path().into(),
        String::new(),
        false,
    )
    .unwrap();
    assert_eq!(
        job.reopen()
            .unwrap()
            .selected()
            .iter()
            .map(|i| i.depot)
            .collect::<Vec<_>>(),
        [101, 202]
    );
}
#[test]
fn cached_os_data_survives_queue_and_unequal_depot_contents() {
    let tmp = tempfile::tempdir().unwrap();
    let mut a = fixture(
        tmp.path(),
        &[(201, BUNDLE, 1), (202, BUNDLE, 2), (203, "extra", 3)],
        false,
    );
    let rules = serde_json::from_str::<depot_workbench::platform::Rules>(
        r#"{"201":["windows",200,null],"202":["linux",200,null],"203":["macos",200,null]}"#,
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("100.json"),
        serde_json::to_vec(&rules).unwrap(),
    )
    .unwrap();
    depot_workbench::platform::apply(&mut a, &rules);
    let c = Catalog::new(a, "Linux".into());
    let job = Entry::capture(
        &c,
        tmp.path().join("fixture.zip"),
        tmp.path().into(),
        String::new(),
        false,
    )
    .unwrap();
    let selected = job.reopen_with_cache(Some(tmp.path())).unwrap().selected();
    assert_eq!(
        selected.iter().map(|i| i.depot).collect::<Vec<_>>(),
        [101, 202]
    );
}

#[test]
fn unknown_variants_keep_nonoverlapping_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let mut a = fixture(tmp.path(), &[(201, BUNDLE, 1), (202, BUNDLE, 2)], false);
    a.depots[3].files.push(File {
        path: "extra.txt".into(),
        size: 3,
        hash: vec![8; 20],
        ..Default::default()
    });
    let mut c = Catalog::new(a, "Linux".into());
    let v = c.change(
        Query::default(),
        Action {
            kind: "prefer".into(),
            id: 4,
            ..Default::default()
        },
    );
    assert!(v["conflict"].is_null());
    let selected = c.selected();
    assert_eq!(selected.len(), 3);
    assert!(selected
        .iter()
        .any(|i| i.file.path == "extra.txt" && i.depot == 201));
    assert!(selected
        .iter()
        .any(|i| i.file.path == BUNDLE && i.depot == 202));
}
