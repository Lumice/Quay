#[path = "../tools/fixture/mod.rs"]
mod fixture;
use depot_workbench::{
    archive::{Archive, Depot, File},
    catalog::{Action, Catalog, Query},
    engine::{self, Job, Options},
    queue::{Entry, Queue},
};
use fixture::*;
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

fn archive() -> Archive {
    Archive {
        name: "Synthetic".into(),
        depots: vec![Depot {
            id: 1,
            key: Some(KEY),
            platform: "Any",
            files: vec![
                File {
                    path: "a".into(),
                    size: 3,
                    ..Default::default()
                },
                File {
                    path: "b".into(),
                    size: 4,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    }
}
fn entry(dir: &Path, source: &str) -> Entry {
    let mut c = Catalog::new(archive(), "All".into());
    c.change(Query::default(), Action::default());
    c.change(
        Query::default(),
        Action {
            kind: "toggle".into(),
            id: 0,
            value: false,
            ..Default::default()
        },
    );
    Entry::capture(
        &c,
        dir.join(source),
        dir.join("dest"),
        "localhost:9010".into(),
        true,
    )
    .unwrap()
}
#[test]
fn persisted_fifo_and_crash_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    {
        let mut q = Queue::open(p).unwrap();
        assert!(Queue::open(p).is_err());
        q.add(entry(p, "first.zip")).unwrap();
        assert!(q.add(entry(p, "first.zip")).is_err());
        q.add(entry(p, "second.zip")).unwrap();
        q.set_rate(4096).unwrap();
        q.begin(1).unwrap();
        assert!(q.edit(2, "up").is_err());
        assert!(q.edit(1, "remove").is_err());
    }
    let mut q = Queue::open(p).unwrap();
    assert_eq!(q.rate(), 4096);
    assert_eq!(q.view()["running"], true);
    let job = q.begin(1).unwrap();
    let files = job.restore(archive()).unwrap().selected();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].file.path, "b");
    assert_eq!(job.dest, p.join("dest"));
    assert!(job.https);
    let mut changed = archive();
    changed.depots[0].files[1].size += 1;
    assert!(job.restore(changed).is_err());
    assert!(!std::fs::read_to_string(p.join("queue.json"))
        .unwrap()
        .contains("key"));
    q.finish(true).unwrap();
    drop(q);
    let mut q = Queue::open(p).unwrap();
    assert_eq!(q.view()["running"], true);
    q.begin(2).unwrap();
    q.finish(true).unwrap();
    assert_eq!(q.view()["running"], false);
    assert_eq!(q.view()["jobs"], serde_json::json!([]));
}
#[test]
fn pause_stop_remove_and_reorder() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let mut q = Queue::open(p).unwrap();
    q.add(entry(p, "1")).unwrap();
    q.add(entry(p, "2")).unwrap();
    q.edit(1, "down").unwrap();
    assert_eq!(q.view()["jobs"][0]["id"], 2);
    q.begin(2).unwrap();
    q.set_running(false).unwrap();
    drop(q);
    let mut q = Queue::open(p).unwrap();
    assert_eq!(q.view()["running"], false);
    q.begin(2).unwrap();
    q.finish(false).unwrap();
    assert_eq!(q.view()["running"], false);
    q.edit(2, "remove").unwrap();
    assert_eq!(q.view()["jobs"][0]["id"], 1);
    assert!(q.set_rate(1).is_err());
}
async fn limited_job(
    rate: u64,
) -> (
    Arc<Job>,
    tokio::task::JoinHandle<anyhow::Result<()>>,
    usize,
    tempfile::TempDir,
) {
    let mut store = Store::new();
    let mut items = vec![];
    for i in 0..4 {
        let mut x = (i + 1) as u64;
        let data: Vec<_> = (0..if rate > 1 << 20 { 512 << 10 } else { 32768 })
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect();
        let c = chunk(&data, "zstd", 0, &mut store);
        items.push(item(i, &data, vec![c]));
    }
    let len = store.values().map(Vec::len).sum();
    let dir = tempfile::tempdir().unwrap();
    let j = Arc::new(Job::default());
    j.set_rate(rate);
    let opts = Options {
        dest: dir.path().to_owned(),
        hosts: vec![server(store, 404).await],
        ..Default::default()
    };
    let handle = tokio::spawn(engine::run(items, opts, j.clone()));
    (j, handle, len, dir)
}
#[tokio::test]
async fn bandwidth_cap_and_live_unlimit() {
    let rate = 256 * 1024;
    let (j, task, n, _dir) = limited_job(rate).await;
    let start = Instant::now();
    task.await.unwrap().unwrap();
    assert!(start.elapsed().as_secs_f64() > 0.9 * n as f64 / rate as f64);
    assert_eq!(j.stats.lock().unwrap().received, n as u64);
    let (j, task, _, _dir) = limited_job(1024).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!task.is_finished());
    j.set_rate(0);
    tokio::time::timeout(Duration::from_secs(3), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn connections_share_one_budget_and_stop_interrupts_wait() {
    let rate = 4 << 20;
    let (job, task, len, _dir) = limited_job(rate).await;
    let start = Instant::now();
    tokio::time::sleep(Duration::from_millis(70)).await;
    assert!(job.stats.lock().unwrap().connections > 1);
    task.await.unwrap().unwrap();
    let elapsed = start.elapsed().as_secs_f64();
    eprintln!("{} bytes in {:.3}s at 4 MiB/s aggregate", len, elapsed);
    assert!(elapsed > 0.9 * len as f64 / rate as f64);
    assert_eq!(job.stats.lock().unwrap().received, len as u64);
    let (job, task, _, _dir) = limited_job(1024).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    job.control.store(2, std::sync::atomic::Ordering::Relaxed);
    let result = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap();
    assert!(result.unwrap_err().to_string().contains("Stopped"));
}

#[test]
fn stop_between_jobs_survives_relaunch() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut q = Queue::open(dir).unwrap();
    q.add(entry(dir, "one")).unwrap();
    q.add(entry(dir, "two")).unwrap();
    q.begin(1).unwrap();
    q.finish(true).unwrap();
    assert_eq!(q.view()["running"], true);
    q.set_running(false).unwrap();
    assert!(q.set_running(true).is_err());
    drop(q);
    let next = Queue::open(dir).unwrap().view();
    assert_eq!(next["running"], false);
    assert_eq!(next["jobs"][0]["id"], 2);
}
