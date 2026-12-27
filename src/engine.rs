use crate::{
    archive::{safe, Chunk, File},
    codec::{self, Key},
};
use anyhow::{anyhow, bail, ensure, Context, Result};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use futures_util::{stream::FuturesUnordered, StreamExt};
use rayon::prelude::*;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering::*},
        Arc, Mutex,
    },
    time::{Duration, Instant, UNIX_EPOCH},
};
use tokio::sync::Semaphore;

#[derive(Clone)]
pub struct Item {
    pub depot: u32,
    pub index: usize,
    pub key: Option<Key>,
    pub file: File,
}
#[derive(Default, Clone)]
pub struct Options {
    pub dest: PathBuf,
    pub hosts: Vec<String>,
    pub https: bool,
    pub verify: bool,
    pub cache: Option<PathBuf>,
}
#[derive(Default, Clone, Serialize)]
pub struct Stats {
    pub phase: String,
    pub server: String,
    pub connections: usize,
    pub retries: usize,
    pub total: u64,
    pub done: u64,
    pub reused: u64,
    pub received: u64,
    pub requests: u64,
    pub mismatches: usize,
    pub examples: Vec<String>,
    pub network: f64,
    pub decrypt: f64,
    pub expand: f64,
    pub write: f64,
    pub check: f64,
    #[serde(skip)]
    pub files: HashMap<usize, u64>,
    pub depots: HashMap<u32, u64>,
}
#[derive(Default)]
pub struct Job {
    pub control: AtomicU8,
    rate: AtomicU64,
    pace: tokio::sync::Mutex<Option<Instant>>,
    pub stats: Mutex<Stats>,
}
impl Job {
    pub fn set_rate(&self, bytes_per_second: u64) {
        self.rate.store(bytes_per_second, Relaxed);
    }
    // A single clock for all requests. Sleep only on the limited path, and
    // account for timer overshoot so fast limits do not incur a tick per packet.
    async fn receive(&self, bytes: usize) {
        if self.rate.load(Relaxed) != 0 || self.control.load(Relaxed) == 1 {
            let mut last = self.pace.lock().await;
            let mut remaining = bytes as f64;
            let mut since = last
                .take()
                .unwrap_or_else(Instant::now)
                .max(Instant::now() - Duration::from_millis(10));
            loop {
                if self.control.load(Relaxed) == 1 {
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    since = Instant::now();
                    continue;
                }
                let rate = self.rate.load(Relaxed) as f64;
                if rate == 0. {
                    break;
                }
                let delay = Duration::from_secs_f64(remaining / rate);
                let elapsed = since.elapsed();
                if elapsed >= delay {
                    *last = Some(since + delay);
                    break;
                }
                let wait = (delay - elapsed).min(Duration::from_millis(40));
                tokio::time::sleep(wait).await;
                let now = Instant::now();
                let paid = (now - since).as_secs_f64() * rate;
                if paid >= remaining {
                    *last = Some(since + delay);
                    break;
                }
                remaining -= paid;
                since = now;
            }
        }
        self.stats.lock().unwrap().received += bytes as u64;
    }
    fn running(&self) -> Result<()> {
        ensure!(self.control.load(Relaxed) != 2, "Stopped");
        Ok(())
    }
    async fn stopped(&self) {
        while self.control.load(Relaxed) != 2 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    fn credit(&self, it: &Item, n: u64, reused: bool) {
        let mut s = self.stats.lock().unwrap();
        s.done += n;
        if reused {
            s.reused += n
        }
        *s.files.entry(it.index).or_default() += n;
        *s.depots.entry(it.depot).or_default() += n;
    }
}
pub fn host_ok(host: &str) -> bool {
    let (name, port) = host
        .split_once(':')
        .map_or((host, None), |(n, p)| (n, Some(p)));
    port.is_none_or(|p| {
        p.bytes().all(|c| c.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|n| n > 0)
    }) && name.len() <= 253
        && name.split('.').all(|s| {
            !s.is_empty()
                && s.len() <= 63
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}
#[derive(Deserialize)]
struct Server {
    host: String,
    r#type: String,
    #[serde(default)]
    https_support: String,
    #[serde(default)]
    weighted_load: f64,
}
async fn servers(client: &Client, https: bool) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Response {
        response: List,
    }
    #[derive(Deserialize)]
    struct List {
        servers: Vec<Server>,
    }
    let mut list=client.get("https://api.steampowered.com/IContentServerDirectoryService/GetServersForSteamPipe/v1/?cell_id=0").timeout(Duration::from_secs(15)).send().await?.error_for_status()?.json::<Response>().await?.response.servers;
    list.retain(|s| {
        matches!(s.r#type.as_str(), "CDN" | "SteamCache")
            && host_ok(&s.host)
            && if https {
                s.https_support != "unavailable"
            } else {
                s.https_support != "mandatory"
            }
    });
    list.sort_by(|a, b| a.weighted_load.total_cmp(&b.weighted_load));
    let mut seen = HashSet::new();
    Ok(list
        .into_iter()
        .map(|s| s.host)
        .filter(|s| seen.insert(s.clone()))
        .collect())
}

fn output(dir: &Dir, it: &Item, write: bool) -> Result<fs::File> {
    let mut opts = OpenOptions::new();
    opts.read(true).write(write).create(write);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let f = dir.open_with(&it.file.path, &opts)?.into_std();
    let meta = f.metadata()?;
    ensure!(meta.is_file(), "Expected a regular file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(!write || meta.nlink() == 1, "Refusing to edit a hard link");
    }
    #[cfg(windows)]
    ensure!(
        !write || winapi_util::file::information(&f)?.number_of_links() == 1,
        "Refusing to edit a hard link"
    );
    Ok(f)
}
fn allocate(f: &fs::File, size: u64) -> Result<()> {
    let mut current = f.metadata()?.len();
    if current > size {
        f.set_len(size)?
    }
    if current >= size {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        // ntfs3 rejects large length extensions. Other filesystems can reserve in one call.
        let mut stat = std::mem::MaybeUninit::uninit();
        let ntfs = unsafe {
            libc::fstatfs(f.as_raw_fd(), stat.as_mut_ptr()) == 0
                && stat.assume_init().f_type == 0x7366746e
        };
        if !ntfs {
            let rc = unsafe { libc::fallocate(f.as_raw_fd(), 0, 0, size.try_into()?) };
            if rc == 0 {
                return Ok(());
            }
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::ENOSPC) {
                return Err(err.into());
            }
        }
    }
    let mut step = 512 << 20;
    while current < size {
        let next = (current + step).min(size);
        match f.set_len(next) {
            Err(e) if e.raw_os_error() == Some(22) && step > 16 << 20 => step = 16 << 20,
            result => {
                result?;
                current = next
            }
        }
    }
    Ok(())
}
#[cfg(unix)]
fn put(f: &fs::File, buf: &[u8], at: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    f.write_all_at(buf, at)
}
#[cfg(windows)]
fn put(f: &fs::File, mut buf: &[u8], mut at: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = f.seek_write(buf, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        buf = &buf[n..];
        at += n as u64
    }
    Ok(())
}
fn digest(mut f: fs::File, job: &Job) -> Result<Vec<u8>> {
    let mut h = Sha1::new();
    let mut buf = vec![0; 256 << 10];
    loop {
        job.running()?;
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().to_vec())
}
fn stamp(f: &fs::File, it: &Item) -> Result<String> {
    let m = f.metadata()?;
    Ok(format!(
        "{}-{}-{}",
        hex::encode(&it.file.hash),
        m.len(),
        m.modified()?.duration_since(UNIX_EPOCH)?.as_nanos()
    ))
}
pub(crate) fn path_key(path: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(windows) {
        std::borrow::Cow::Owned(path.to_lowercase())
    } else {
        std::borrow::Cow::Borrowed(path)
    }
}
pub(crate) fn same_output(a: &File, b: &File) -> bool {
    a.directory() == b.directory()
        && a.hash == b.hash
        && a.size == b.size
        && a.symlink() == b.symlink()
        && (!a.symlink() || a.link == b.link)
}
pub(crate) fn check_conflicts<'a>(files: impl Iterator<Item = (u32, &'a File)>) -> Result<()> {
    let mut seen = HashMap::new();
    for (id, f) in files {
        if let Some((other, prev)) = seen.insert(path_key(&f.path), (id, f)) {
            ensure!(
                same_output(prev, f),
                "Depots {other} and {id} conflict at {}. Choose which copy to keep.",
                f.path
            );
        }
    }
    Ok(())
}
fn validate(items: &mut [Item], verify: bool) -> Result<()> {
    check_conflicts(items.iter().map(|it| (it.depot, &it.file)))?;
    for it in items {
        let f = &mut it.file;
        safe(&f.path)?;
        if f.directory() {
            continue;
        }
        if f.symlink() {
            safe(&f.link)?;
            continue;
        }
        ensure!(f.hash.len() == 20, "Missing SHA-1 for {}", f.path);
        if verify {
            continue;
        }
        ensure!(
            f.size == 0 || it.key.is_some(),
            "Missing key for depot {}. Place its Lua file beside the manifest.",
            it.depot
        );
        f.chunks.sort_unstable_by_key(|c| c.offset);
        let mut n = 0;
        for c in &f.chunks {
            ensure!(
                c.offset == n
                    && c.id.len() == 20
                    && (1..=codec::LIMIT).contains(&(c.size as usize)),
                "Invalid chunk map for {}",
                f.path
            );
            n += c.size as u64;
        }
        ensure!(n == f.size, "Incomplete chunk map for {}", f.path);
    }
    Ok(())
}
type Cache = HashMap<String, String>;
fn prepare(dir: &Dir, it: &Item, job: &Job, verify: bool, cache: &Cache) -> Result<Vec<usize>> {
    job.running()?;
    let f = &it.file;
    let path = Path::new(&f.path);
    if verify {
        let good = if f.directory() {
            dir.is_dir(path)
        } else if f.symlink() {
            dir.read_link(path).is_ok_and(|p| p == Path::new(&f.link))
        } else {
            match output(dir, it, false) {
                Ok(file) => file.metadata()?.len() == f.size && digest(file, job)? == f.hash,
                Err(_) => false,
            }
        };
        if !good {
            let mut s = job.stats.lock().unwrap();
            s.mismatches += 1;
            if s.examples.len() < 20 {
                s.examples.push(f.path.clone());
            }
        }
        job.credit(it, f.size, true);
        return Ok(vec![]);
    }
    if f.directory() {
        dir.create_dir_all(path)?;
        return Ok(vec![]);
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        dir.create_dir_all(parent)?;
    }
    if f.symlink() {
        return Ok(vec![]);
    }
    ensure!(
        f.size == 0 || it.key.is_some(),
        "Missing depot key. Place the corresponding Lua file beside the manifest."
    );
    let mut file = output(dir, it, true)?;
    let old = file.metadata()?.len();
    if old == f.size && cache.get(&f.path) == Some(&stamp(&file, it)?) {
        job.credit(it, f.size, true);
        return Ok(vec![]);
    }
    allocate(&file, f.size)?;
    let mut missing = Vec::new();
    let mut buf = vec![];
    let mut good = 0;
    for (i, c) in f.chunks.iter().enumerate() {
        job.running()?;
        if c.offset + c.size as u64 <= old {
            buf.resize(c.size as usize, 0);
            file.read_exact(&mut buf)?;
            if codec::adler(&buf) == c.sum {
                good += c.size as u64;
                continue;
            }
        }
        missing.push(i);
    }
    // A checksum collision on disk must not leave the file permanently unrepairable.
    if missing.is_empty() && digest(output(dir, it, false)?, job)? != f.hash {
        missing = (0..f.chunks.len()).collect();
        good = 0
    }
    if good > 0 {
        job.credit(it, good, true)
    }
    Ok(missing)
}
struct Work {
    chunk: Chunk,
    targets: Vec<(usize, u64)>,
}
struct Pipeline {
    dir: Dir,
    items: Vec<Item>,
    client: Client,
    hosts: Vec<String>,
    https: bool,
    job: Arc<Job>,
    remaining: Vec<AtomicUsize>,
    writers: Arc<Semaphore>,
    buffers: Mutex<Vec<Vec<u8>>>,
    memory: Semaphore,
}
impl Pipeline {
    fn buffer(&self) -> Vec<u8> {
        self.buffers.lock().unwrap().pop().unwrap_or_default()
    }
    fn recycle(&self, mut buf: Vec<u8>) {
        buf.clear();
        let mut pool = self.buffers.lock().unwrap();
        if pool.len() < 24 && buf.capacity() <= 2 << 20 {
            pool.push(buf)
        }
    }
    async fn get(&self, host: &str, depot: u32, c: &Chunk) -> Result<Option<Vec<u8>>> {
        let scheme = if self.https { "https" } else { "http" };
        let url = format!(
            "{scheme}://{host}/depot/{depot}/chunk/{}",
            hex::encode(&c.id)
        );
        let mut r = tokio::time::timeout(Duration::from_secs(15), self.client.get(url).send())
            .await
            .context("Content server timed out")??;
        if r.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        r = r.error_for_status()?;
        let mut data = self.buffer();
        let limit = c.size as usize + (128 << 10);
        data.reserve((c.packed as usize).min(limit));
        // Do not count bandwidth pacing or time paused against network timeouts.
        while let Some(b) = tokio::time::timeout(Duration::from_secs(15), r.chunk())
            .await
            .context("Chunk read timed out")??
        {
            ensure!(data.len() + b.len() <= limit, "Oversized chunk");
            self.job.receive(b.len()).await;
            data.extend_from_slice(&b)
        }
        Ok(Some(data))
    }
    async fn chunk(self: Arc<Self>, work: Work, seq: usize) -> Result<()> {
        let c = &work.chunk;
        let it = &self.items[work.targets[0].0];
        let _budget = self.memory.acquire_many(2 * c.size + (256 << 10)).await?;
        let key = it.key.context("Missing depot key")?;
        let mut misses = HashSet::new();
        let mut last = String::new();
        for turn in 0..self.hosts.len().max(3) {
            self.job.running()?;
            let host = &self.hosts[(seq % self.hosts.len().min(4) + turn) % self.hosts.len()];
            if misses.contains(host) {
                continue;
            }
            {
                let mut s = self.job.stats.lock().unwrap();
                s.server.clone_from(host);
                s.requests += 1;
                s.connections += 1;
            }
            let start = Instant::now();
            let received = tokio::select! {
                response = self.get(host, it.depot, c) => response,
                _ = self.job.stopped() => Err(anyhow!("Stopped"))
            };
            {
                let mut s = self.job.stats.lock().unwrap();
                s.network += start.elapsed().as_secs_f64();
                s.connections -= 1;
            }
            self.job.running()?;
            match received {
                Ok(Some(mut data)) => {
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    let p = self.clone();
                    let (size, sum) = (c.size, c.sum);
                    rayon::spawn(move || {
                        let result = (|| -> Result<_> {
                            let t = Instant::now();
                            let plain = codec::decrypt(&key, &mut data)?;
                            let decrypt = t.elapsed();
                            let t = Instant::now();
                            let mut buf = p.buffer();
                            codec::expand(plain, size as usize, &mut buf)?;
                            ensure!(codec::adler(&buf) == sum, "Adler-32 mismatch");
                            let mut s = p.job.stats.lock().unwrap();
                            s.decrypt += decrypt.as_secs_f64();
                            s.expand += t.elapsed().as_secs_f64();
                            Ok(buf)
                        })();
                        p.recycle(data);
                        let _ = tx.send(result);
                    });
                    match rx.await? {
                        Ok(buf) => {
                            let permit = self.writers.clone().acquire_owned().await?;
                            let p = self.clone();
                            return tokio::task::spawn_blocking(move || {
                                let t = Instant::now();
                                let mut completed = vec![];
                                for (index, at) in work.targets {
                                    let dst = &p.items[index];
                                    let file = output(&p.dir, dst, true)?;
                                    put(&file, &buf, at).with_context(|| dst.file.path.clone())?;
                                    p.job.credit(dst, buf.len() as u64, false);
                                    // The last positional write owns verification for this file.
                                    if p.remaining[index].fetch_sub(1, AcqRel) == 1 {
                                        completed.push(index);
                                    }
                                }
                                p.recycle(buf);
                                p.job.stats.lock().unwrap().write += t.elapsed().as_secs_f64();
                                drop(permit);
                                // Release the writer slot while the next file is downloading.
                                for index in completed {
                                    let t = Instant::now();
                                    let item = &p.items[index];
                                    let file = output(&p.dir, item, true)?;
                                    file.sync_data()?;
                                    ensure!(
                                        digest(file, &p.job)? == item.file.hash,
                                        "SHA-1 mismatch for {}",
                                        item.file.path
                                    );
                                    p.job.stats.lock().unwrap().check += t.elapsed().as_secs_f64();
                                }
                                Ok(())
                            })
                            .await?;
                        }
                        Err(e) => last = format!("{host}: {e:#}"),
                    }
                }
                Ok(None) => {
                    misses.insert(host.clone());
                    if misses.len() == self.hosts.len() {
                        bail!(
                            "404 on every server for {} ({})",
                            it.file.path,
                            hex::encode(&c.id)
                        )
                    }
                }
                Err(e) => last = format!("{host}: {e:#}"),
            }
            self.job.stats.lock().unwrap().retries += 1;
            if turn + 1 >= self.hosts.len() {
                tokio::time::sleep(Duration::from_millis(100 << turn.min(4))).await
            }
        }
        bail!("{}: {last}", it.file.path)
    }
}
pub async fn run(mut items: Vec<Item>, options: Options, job: Arc<Job>) -> Result<()> {
    ensure!(!items.is_empty(), "Select files first");
    job.running()?;
    validate(&mut items, options.verify)?;
    // One writer per physical destination, even when several depots ship the same file.
    let mut unique = HashSet::new();
    items.retain(|i| unique.insert(path_key(&i.file.path).into_owned()));
    drop(unique);
    items.sort_by_key(|i| std::cmp::Reverse(i.file.size));
    {
        let mut s = job.stats.lock().unwrap();
        s.phase = "Checking".into();
        s.total = items
            .iter()
            .try_fold(0u64, |sum, i| sum.checked_add(i.file.size))
            .context("Selection size overflow")?;
    }
    if !options.verify {
        fs::create_dir_all(&options.dest)?;
    }
    if options.verify && !options.dest.try_exists()? {
        let mut s = job.stats.lock().unwrap();
        s.mismatches = items.iter().filter(|i| !i.file.directory()).count();
        s.examples = items
            .iter()
            .filter(|i| !i.file.directory())
            .take(20)
            .map(|i| i.file.path.clone())
            .collect();
        s.done = s.total;
        return Ok(());
    }
    let dir = Dir::open_ambient_dir(&options.dest, ambient_authority())?;
    let cache: Cache = options
        .cache
        .as_ref()
        .and_then(|p| fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let start = Instant::now();
    let missing: Vec<_> = items
        .par_iter()
        .map(|i| {
            prepare(&dir, i, &job, options.verify, &cache).with_context(|| i.file.path.clone())
        })
        .collect::<Result<_>>()?;
    job.stats.lock().unwrap().check = start.elapsed().as_secs_f64();
    if options.verify {
        return Ok(());
    }
    let mut queue = VecDeque::<Work>::new();
    // IDs name plaintext. Fetch with the first source depot's key, then fan out.
    let mut ids = HashMap::new();
    let remaining = missing
        .iter()
        .map(|list| AtomicUsize::new(list.len()))
        .collect();
    for (i, list) in missing.into_iter().enumerate() {
        let it = &items[i];
        for j in list {
            let c = &it.file.chunks[j];
            let index = *ids.entry(c.id.clone()).or_insert_with(|| {
                queue.push_back(Work {
                    chunk: c.clone(),
                    targets: vec![],
                });
                queue.len() - 1
            });
            let w = &mut queue[index];
            ensure!(
                (w.chunk.size, w.chunk.sum) == (c.size, c.sum),
                "Conflicting chunk metadata"
            );
            w.targets.push((i, c.offset));
        }
    }
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(4))
        .pool_max_idle_per_host(32)
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut hosts = options.hosts;
    if !queue.is_empty() {
        if hosts.is_empty() {
            hosts = tokio::select! {
                result=servers(&client,options.https)=>result?,
                _=job.stopped()=>bail!("Stopped"),
            }
        }
        ensure!(
            !hosts.is_empty() && hosts.iter().all(|s| host_ok(s)),
            "No usable content servers"
        );
    }
    let p = Arc::new(Pipeline {
        dir,
        items,
        client,
        hosts,
        https: options.https,
        job: job.clone(),
        remaining,
        writers: Arc::new(Semaphore::new(4)),
        buffers: Mutex::default(),
        memory: Semaphore::new(192 << 20),
    });
    job.stats.lock().unwrap().phase = "Downloading".into();
    let mut pending = FuturesUnordered::new();
    let (mut seq, mut limit) = (0, 32);
    let mut error = None;
    let mut sample = (Instant::now(), 0, 0, 0.);
    loop {
        let control = job.control.load(Relaxed);
        if control == 2 && error.is_none() {
            error = Some(anyhow!("Stopped"))
        }
        let rate = job.rate.load(Relaxed);
        let concurrency = if rate == 0 {
            limit
        } else {
            limit.min(rate.div_ceil(1024 * 1024) as usize)
        };
        while control == 0 && pending.len() < concurrency && error.is_none() {
            let Some(w) = queue.pop_front() else { break };
            pending.push(p.clone().chunk(w, seq));
            seq += 1;
        }
        if pending.is_empty() {
            if let Some(e) = error {
                return Err(e);
            }
            if queue.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        }
        if let Some(Err(e)) = pending.next().await {
            error.get_or_insert(e);
        }
        if sample.0.elapsed() > Duration::from_millis(250) {
            let s = job.stats.lock().unwrap();
            let speed = (s.received - sample.1) as f64 / sample.0.elapsed().as_secs_f64();
            if s.retries > sample.2 {
                limit = (limit / 2).max(4)
            } else if speed > sample.3 * 1.03 {
                limit = (limit + 4).min(64)
            }
            sample = (Instant::now(), s.received, s.retries, speed);
        }
    }
    job.running()?;
    job.stats.lock().unwrap().phase = "Verifying".into();
    let t = Instant::now();
    let state: Cache = p
        .items
        .par_iter()
        .filter(|it| !it.file.directory() && !it.file.symlink())
        .map(|it| -> Result<_> {
            job.running()?;
            let file = output(&p.dir, it, true)?;
            if it.file.size == 0 {
                file.sync_data()?;
                ensure!(
                    digest(output(&p.dir, it, false)?, &job)? == it.file.hash,
                    "SHA-1 mismatch for {}",
                    it.file.path
                );
            }
            #[cfg(unix)]
            if it.file.flags & 32 != 0 {
                use std::os::unix::fs::PermissionsExt;
                let mut perm = file.metadata()?.permissions();
                perm.set_mode(perm.mode() | 0o111);
                file.set_permissions(perm)?;
            }
            Ok((it.file.path.clone(), stamp(&file, it)?))
        })
        .collect::<Result<_>>()?;
    for it in p.items.iter().filter(|i| i.file.symlink()) {
        let f = &it.file;
        if p.dir
            .read_link(&f.path)
            .is_ok_and(|l| l == Path::new(&f.link))
        {
            continue;
        }
        #[cfg(unix)]
        p.dir.symlink(&f.link, &f.path)?;
        #[cfg(windows)]
        if p.dir
            .is_dir(Path::new(&f.path).parent().unwrap().join(&f.link))
        {
            p.dir.symlink_dir(&f.link, &f.path)?
        } else {
            p.dir.symlink_file(&f.link, &f.path)?
        }
    }
    job.stats.lock().unwrap().check += t.elapsed().as_secs_f64();
    if let Some(path) = options.cache {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, serde_json::to_vec(&state)?)?;
    }
    Ok(())
}
