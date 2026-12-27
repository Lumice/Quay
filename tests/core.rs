#[path = "../tools/fixture/mod.rs"]
mod fixture;
use base64::{engine::general_purpose::STANDARD, Engine};
use depot_workbench::{archive::*, codec::*, engine::*};
use fixture::*;
use prost::Message;
use std::{fs, io::Write, sync::Arc};

#[test]
fn guarded_paths_and_hosts() {
    for bad in [
        "/etc/passwd",
        "D:/a",
        "a/../b",
        "../a",
        "a\\..\\b",
        "foo\0bar",
        "//share",
        "a/con.txt",
        "x:stream",
        "a//b",
        "a/.. ",
    ] {
        assert!(safe(bad).is_err(), "{bad}")
    }
    safe("A folder/grün.dat").unwrap();
    for bad in [
        "https://host",
        "bad:0",
        "a:65536",
        "a/path",
        "n@host",
        "-h",
        "..",
        "",
    ] {
        assert!(!host_ok(bad))
    }
    assert!(host_ok("cdn-1.example.org:443"))
}
#[test]
fn checks_and_crypto() {
    assert_eq!(adler(b"abc"), 0x024a0126);
    assert_eq!(
        hex::encode(sha(b"abc")),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    for kind in ["zip", "zstd", "lzma"] {
        let mut body = encode(kind, b"abc");
        let plain = decrypt(&KEY, &mut body).unwrap();
        let mut out = vec![];
        expand(plain, 3, &mut out).unwrap();
        assert_eq!(out, b"abc");
        assert!(expand(plain, 4, &mut out).is_err());
    }
    assert!(decrypt(&KEY, &mut [0; 16]).is_err());
    assert!(expand(b"VZa", 1, &mut vec![]).is_err())
}
#[test]
fn encrypted_wrapped_lua_platform_and_inference() {
    let tmp = tempfile::tempdir().unwrap();
    let mut text = "-- MAIN APP\naddappid(9) -- Sample®\n".to_string();
    let mut zip = zip::ZipWriter::new(fs::File::create(tmp.path().join("input.zip")).unwrap());
    let opt = zip::write::SimpleFileOptions::default();
    for (i, paths) in [
        vec!["a/x.exe", "a/t.bat", "b/hi.msi", "b/test.cmd", "b/other.sh"],
        vec!["a/game.dll"],
        vec!["c/bin.x86_64", "c/y.so.1.2"],
        vec!["a/1", "c/2"],
        vec!["X.app/Contents/game"],
        vec!["z/y.sh", "z/x.exe"],
        vec!["_CommonRedist/test.dat"],
    ]
    .iter()
    .enumerate()
    {
        let id = (i + 1) as u8;
        if id == 2 {
            text.push_str("-- DLCS WITH DEPOTS\n-- Sample - Bonus (AppID: 2)\n")
        }
        text += &format!("addappid({id}, 1, \"{}\")\n", hex::encode(KEY));
        let mut payload = vec![];
        for path in paths {
            let f = File {
                path: STANDARD.encode(encrypt(format!("{}\0", path.replace('/', "\\")).as_bytes())),
                size: 1,
                ..Default::default()
            };
            payload.push(10);
            f.encode_length_delimited(&mut payload).unwrap();
        }
        let mut bytes = 0x71F617D0u32.to_le_bytes().to_vec();
        bytes.extend((payload.len() as u32).to_le_bytes());
        bytes.extend(payload);
        bytes.extend(0x1F4812BEu32.to_le_bytes());
        bytes.extend(4u32.to_le_bytes());
        bytes.extend([8, id, 32, 1]);
        let mut inner = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        inner.start_file("data", opt).unwrap();
        inner.write_all(&bytes).unwrap();
        let wrapped = inner.finish().unwrap().into_inner();
        zip.start_file(format!("{id}_1.manifest"), opt).unwrap();
        zip.write_all(&wrapped).unwrap();
        fs::write(tmp.path().join(format!("{id}_1.manifest")), wrapped).unwrap();
    }
    zip.start_file("x.lua", opt).unwrap();
    zip.write_all(text.as_bytes()).unwrap();
    zip.finish().unwrap();
    fs::write(tmp.path().join("x.lua"), text).unwrap();
    for p in ["input.zip", "x.lua"] {
        let a = read(&tmp.path().join(p)).unwrap();
        assert_eq!(a.name, "Sample®");
        assert_eq!(a.depots[1].name, "Bonus");
        assert!(a.depots[1].inferred);
        assert!(a.depots.last().unwrap().redist);
        assert_eq!(
            a.depots.iter().map(|d| d.platform).collect::<Vec<_>>(),
            ["Windows", "Windows", "Linux", "Any", "macOS", "Any", "Any"]
        );
    }
    assert_eq!(
        read(&tmp.path().join("1_1.manifest")).unwrap().depots[0].files[0].path,
        "a/x.exe"
    );
    fs::write(tmp.path().join("broken.manifest"), b"abc").unwrap();
    assert!(read(&tmp.path().join("broken.manifest")).is_err());
}

#[tokio::test]
async fn shared_out_of_order_resume_verify() {
    let t = tempfile::tempdir().unwrap();
    let mut store = Store::new();
    let a = chunk(b"abc", "lzma", 0, &mut store);
    let b = chunk(b"def", "zip", 3, &mut store);
    let items = vec![
        item(1, b"abcdef", vec![b, a.clone()]),
        item(2, b"abc", vec![a]),
    ];
    let mut opts = Options {
        dest: t.path().into(),
        hosts: vec![server(store, 404).await],
        cache: Some(t.path().join("cache")),
        ..Default::default()
    };
    for (requests, reuse) in [(2, 0), (0, 9), (1, 6)] {
        if requests == 1 {
            fs::write(t.path().join("part1"), b"abc").unwrap()
        }
        let j = Arc::new(Job::default());
        run(items.clone(), opts.clone(), j.clone()).await.unwrap();
        let s = j.stats.lock().unwrap();
        assert_eq!((s.requests, s.reused, s.done), (requests, reuse, 9));
        assert_eq!(fs::read(t.path().join("part1")).unwrap(), b"abcdef");
    }
    opts.verify = true;
    fs::write(t.path().join("part2"), b"bad").unwrap();
    let j = Arc::new(Job::default());
    run(items, opts, j.clone()).await.unwrap();
    assert_eq!(j.stats.lock().unwrap().mismatches, 1);
    assert_eq!(fs::read(t.path().join("part2")).unwrap(), b"bad");
}
#[tokio::test]
async fn rotation_and_checks() {
    let mut store = Store::new();
    let c = chunk(b"hello", "zstd", 0, &mut store);
    let good = server(store, 404).await;
    let missing = server(Store::new(), 404).await;
    let failure = server(Store::new(), 503).await;
    for (hosts, corrupt, expected) in [
        (vec![failure, missing.clone(), good.clone()], 0, ""),
        (
            vec![missing, server(Store::new(), 404).await],
            0,
            "404 on every server for part1",
        ),
        (vec![good.clone()], 1, "SHA-1"),
        (vec![good], 2, "Adler-32"),
    ] {
        let t = tempfile::tempdir().unwrap();
        let mut i = item(1, b"hello", vec![c.clone()]);
        if corrupt == 1 {
            i.file.hash[0] ^= 1
        }
        if corrupt == 2 {
            i.file.chunks[0].sum += 1
        }
        let r = run(
            vec![i],
            Options {
                dest: t.path().into(),
                hosts,
                ..Default::default()
            },
            Arc::default(),
        )
        .await;
        if expected.is_empty() {
            r.unwrap()
        } else {
            assert!(r.unwrap_err().to_string().contains(expected))
        }
    }
}
#[cfg(unix)]
#[tokio::test]
async fn existing_link_escape() {
    let t = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), t.path().join("sub")).unwrap();
    let mut i = item(0, b"", vec![]);
    i.file.path = "sub/file".into();
    assert!(run(
        vec![i],
        Options {
            dest: t.path().into(),
            ..Default::default()
        },
        Arc::default()
    )
    .await
    .is_err());
    assert!(!outside.path().join("file").exists())
}

#[tokio::test]
async fn pause_stop_and_repair() {
    use std::{sync::atomic::Ordering::Relaxed, time::Duration};
    let t = tempfile::tempdir().unwrap();
    let mut store = Store::new();
    let c = chunk(b"hello", "zstd", 0, &mut store);
    let mut entry = item(9, b"hello", vec![c]);
    entry.file.flags = 32;
    let opts = Options {
        dest: t.path().into(),
        hosts: vec![server(store, 404).await],
        ..Default::default()
    };
    let job = Arc::new(Job::default());
    job.control.store(1, Relaxed);
    let active = tokio::spawn(run(vec![entry.clone()], opts.clone(), job.clone()));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(job.stats.lock().unwrap().requests, 0);
    job.control.store(2, Relaxed);
    assert!(active
        .await
        .unwrap()
        .unwrap_err()
        .to_string()
        .contains("Stopped"));
    run(vec![entry.clone()], opts.clone(), Arc::default())
        .await
        .unwrap();
    let path = t.path().join("part9");
    assert_eq!(fs::read(&path).unwrap(), b"hello");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(fs::metadata(&path).unwrap().permissions().mode() & 0o100, 0);
    }
    fs::write(&path, b"hullo").unwrap();
    let job = Arc::new(Job::default());
    run(vec![entry], opts, job.clone()).await.unwrap();
    assert_eq!(job.stats.lock().unwrap().requests, 1);
    assert_eq!(fs::read(&path).unwrap(), b"hello");
}
#[cfg(unix)]
#[tokio::test]
async fn directories_links_and_hardlink_protection() {
    let t = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let opts = Options {
        dest: t.path().into(),
        ..Default::default()
    };
    let mut dir = item(0, b"", vec![]);
    dir.file.flags = 64;
    dir.file.path = "folder".into();
    let mut link = item(1, b"", vec![]);
    link.file.flags = 512;
    link.file.link = "folder".into();
    run(vec![dir, link], opts.clone(), Arc::default())
        .await
        .unwrap();
    assert_eq!(
        fs::read_link(t.path().join("part1")).unwrap(),
        std::path::Path::new("folder")
    );
    let other = outside.path().join("valuable");
    fs::write(&other, b"keep").unwrap();
    fs::hard_link(&other, t.path().join("part2")).unwrap();
    assert!(run(vec![item(2, b"", vec![])], opts, Arc::default())
        .await
        .is_err());
    assert_eq!(fs::read(other).unwrap(), b"keep");
}

#[tokio::test]
async fn shared_plaintext_across_depots() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new();
    let c = chunk(b"same", "zstd", 0, &mut store);
    let first = item(1, b"same", vec![c.clone()]);
    let mut second = item(2, b"same", vec![c]);
    second.depot = 2;
    second.key = Some([98; 32]);
    let job = Arc::new(Job::default());
    run(
        vec![first, second],
        Options {
            dest: dir.path().to_owned(),
            hosts: vec![server(store, 404).await],
            ..Default::default()
        },
        job.clone(),
    )
    .await
    .unwrap();
    let stats = job.stats.lock().unwrap();
    assert_eq!(stats.requests, 1);
    assert_eq!(stats.depots.get(&2), Some(&4));
    assert_eq!(fs::read(dir.path().join("part2")).unwrap(), b"same");
}

#[tokio::test]
async fn validation_precedes_disk_changes_and_missing_folder_verify_is_read_only() {
    let temp = tempfile::tempdir().unwrap();
    let dest = temp.path().join("new");
    let mut store = Store::new();
    let c = chunk(b"abc", "zip", 0, &mut store);
    let a = item(1, b"abc", vec![c.clone()]);
    let mut b = item(2, b"abc", vec![c]);
    b.key = None;
    let opts = Options {
        dest: dest.clone(),
        ..Default::default()
    };
    assert!(
        run(vec![a.clone(), b.clone()], opts.clone(), Arc::default())
            .await
            .is_err()
    );
    assert!(!dest.exists());
    let job = Arc::new(Job::default());
    run(
        vec![a, b],
        Options {
            verify: true,
            ..opts
        },
        job.clone(),
    )
    .await
    .unwrap();
    assert_eq!(job.stats.lock().unwrap().mismatches, 2);
    assert!(!dest.exists());
}
#[tokio::test]
async fn identical_output_is_written_and_counted_once() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::new();
    let c = chunk(b"shared", "zip", 0, &mut store);
    let a = item(1, b"shared", vec![c]);
    let mut b = a.clone();
    b.depot = 2;
    b.index = 2;
    let job = Arc::new(Job::default());
    run(
        vec![a, b],
        Options {
            dest: temp.path().into(),
            hosts: vec![server(store, 404).await],
            ..Default::default()
        },
        job.clone(),
    )
    .await
    .unwrap();
    let stats = job.stats.lock().unwrap();
    assert_eq!((stats.total, stats.done, stats.requests), (6, 6, 1));
}
