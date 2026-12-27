#[path = "../../tools/fixture/mod.rs"]
mod fixture;
use depot_workbench::engine::*;
use fixture::*;
use rayon::prelude::*;
use std::{sync::Arc, time::Instant};
#[tokio::main(worker_threads = 4)]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let kind = args.next().unwrap_or("zstd".to_string());
    let mib: usize = args.next().as_deref().unwrap_or("256").parse()?;
    let scratch = std::env::current_dir()?.canonicalize()?;
    anyhow::ensure!((1..=2048).contains(&mib));
    let temp = tempfile::tempdir_in(scratch)?;
    let parts: Vec<_> = (0..mib.div_ceil(8))
        .into_par_iter()
        .map(|i| {
            let mut data = vec![0; (mib - i * 8).min(8) << 20];
            let mut store = Store::new();
            let mut chunks = vec![];
            let mut x = (i + 1) as u64;
            for (j, buf) in data.chunks_mut(1 << 20).enumerate() {
                for b in buf.as_chunks_mut::<8>().0 {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    b.copy_from_slice(
                        &(if j % 2 == 0 {
                            x
                        } else {
                            i as u64 * 8 + j as u64
                        })
                        .to_le_bytes(),
                    )
                }
                chunks.push(chunk(buf, &kind, (j << 20) as u64, &mut store));
            }
            (item(i, &data, chunks), store)
        })
        .collect();
    let mut all = Store::new();
    let mut items = vec![];
    for (item, store) in parts {
        all.extend(store);
        items.push(item)
    }
    let host = server(all, 404).await;
    let job = Arc::new(Job::default());
    let t = Instant::now();
    run(
        items,
        Options {
            dest: temp.path().into(),
            hosts: vec![host],
            ..Default::default()
        },
        job.clone(),
    )
    .await?;
    let wall = t.elapsed().as_secs_f64();
    let s = job.stats.lock().unwrap();
    let mb = s.total as f64 / 1e6;
    println!("{kind} {mib} MiB in {wall:.4}s = {:.1} MB/s, wire {:.1} MB/s. Per worker MB/s: HTTP {:.1}, decrypt {:.1}, expand + Adler {:.1}, write {:.1}. Checks {:.4}s",mb/wall,s.received as f64/1e6/wall,s.received as f64/1e6/s.network,s.received as f64/1e6/s.decrypt,mb/s.expand,mb/s.write,s.check);
    println!("{}", serde_json::to_string(&*s)?);
    Ok(())
}
