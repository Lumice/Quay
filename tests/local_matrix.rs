use depot_workbench::{
    archive,
    catalog::{Action, Catalog, Query},
    queue::Entry,
};

#[test]
#[ignore = "supply a path-separated set of archives via QUAY_TEST_ARCHIVES"]
fn matrix() {
    let Some(sources) = std::env::var_os("QUAY_TEST_ARCHIVES") else {
        println!("Set QUAY_TEST_ARCHIVES to exercise the local matrix");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let mut failures = 0;
    for src in std::env::split_paths(&sources) {
        let id = src.display();
        let a = match archive::read(&src) {
            Ok(a) => a,
            Err(e) => {
                println!("{id} {e}");
                failures += 1;
                continue;
            }
        };
        assert!(a.warnings.is_empty(), "{id}: {:?}", a.warnings);
        let mut c = Catalog::new(a, "All".into());
        println!(
            "{}: {} depots {} warnings",
            id,
            c.archive.depots.len(),
            c.archive.warnings.len()
        );
        let os = if c.systems.len() < 2 {
            vec!["All".into()]
        } else {
            c.systems.clone()
        };
        for platform in os {
            let view = c.change(
                Query {
                    platform: platform.clone(),
                    ..Default::default()
                },
                Action::default(),
            );
            assert!(
                view["conflict"].is_null(),
                "{id} {platform} {:?}",
                view["conflict"]
            );
            let job = Entry::capture(&c, src.clone(), tmp.path().into(), String::new(), false);
            if let Err(e) = &job {
                println!("  {platform} {e}");
                failures += 1;
            } else {
                let restored = job.unwrap().reopen().unwrap();
                assert_eq!(restored.selection(), c.selection());
                for mut item in restored.selected() {
                    let f = &mut item.file;
                    if f.directory() || f.symlink() {
                        continue;
                    }
                    assert_eq!(f.hash.len(), 20, "{id} invalid hash for {}", f.path);
                    assert!(
                        item.key.is_some() || f.size == 0,
                        "{id} missing key for {}",
                        item.depot
                    );
                    f.chunks.sort_by_key(|ch| ch.offset);
                    let mut at = 0;
                    for ch in &f.chunks {
                        assert_eq!(ch.id.len(), 20);
                        assert_eq!(ch.offset, at, "{id} invalid offset in {}", f.path);
                        at += u64::from(ch.size);
                    }
                    assert_eq!(at, f.size, "{id} invalid size for {}", f.path);
                }
                println!(
                    "  {platform} {} files {} bytes",
                    view["count"], view["bytes"]
                );
            }
        }
    }
    assert_eq!(failures, 0)
}
