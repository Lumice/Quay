//! Durable transfer plans. Only paths, selected row IDs and a catalog digest
//! are retained. The next run obtains keys from the original source again.
use crate::{archive, catalog::Catalog, engine::host_ok};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub source: PathBuf,
    pub name: String,
    pub dest: PathBuf,
    pub cdn: String,
    pub https: bool,
    pub platform: String,
    pub bytes: u64,
    indices: Vec<usize>,
    fingerprint: String,
}
impl Entry {
    pub fn capture(
        c: &Catalog,
        source: PathBuf,
        dest: PathBuf,
        cdn: String,
        https: bool,
    ) -> Result<Self> {
        ensure!(
            source.is_absolute() && dest.is_absolute(),
            "Choose an absolute source and destination"
        );
        ensure!(
            cdn.is_empty() || host_ok(&cdn),
            "Use a hostname with an optional port"
        );
        let (indices, bytes) = c.selection();
        ensure!(!indices.is_empty(), "Select files first");
        c.check_selection(&indices)?;
        Ok(Self {
            id: 0,
            source,
            dest,
            cdn,
            https,
            indices,
            bytes,
            platform: c.platform.clone(),
            name: c.archive.name.clone(),
            fingerprint: c.fingerprint(),
        })
    }
    pub fn reopen(&self) -> Result<Catalog> {
        self.reopen_with_cache(None)
    }
    pub fn reopen_with_cache(&self, cache: Option<&Path>) -> Result<Catalog> {
        let a = archive::read_with_cache(&self.source, cache)
            .with_context(|| format!("Cannot reopen {}", self.source.display()))?;
        self.restore(a)
    }
    pub fn restore(&self, a: archive::Archive) -> Result<Catalog> {
        let mut c = Catalog::new(a, self.platform.clone());
        ensure!(
            c.fingerprint() == self.fingerprint && self.platform == c.platform,
            "The archive changed. Remove this job and select its files again."
        );
        c.restore_selection(&self.indices)?;
        Ok(c)
    }
    fn summary(&self) -> Value {
        json!({"id":self.id,"source":self.source,"dest":self.dest,"name":self.name,"platform":self.platform,"cdn":self.cdn,"https":self.https,"bytes":self.bytes,"count":self.indices.len()})
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
struct Plan {
    jobs: Vec<Entry>,
    serial: u64,
    running: bool,
    rate: u64,
}
pub struct Queue {
    path: PathBuf,
    _lock: fs::File,
    plan: Plan,
    active: Option<u64>,
}
impl Queue {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("queue.lock"))?;
        fs2::FileExt::try_lock_exclusive(&lock)
            .context("Another Quay window owns the download queue")?;
        let path = dir.join("queue.json");
        let plan = match fs::read(&path) {
            Ok(data) => {
                serde_json::from_slice(&data).context("Cannot read the saved download queue")?
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Plan::default(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path,
            _lock: lock,
            plan,
            active: None,
        })
    }
    fn commit(&mut self, mut plan: Plan) -> Result<()> {
        if plan.jobs.is_empty() {
            plan.running = false
        }
        let dir = self.path.parent().unwrap();
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut temp, &plan)?;
        temp.as_file().sync_all()?;
        temp.persist(&self.path)?;
        self.plan = plan;
        #[cfg(unix)]
        fs::File::open(dir)?.sync_all()?;
        Ok(())
    }
    pub fn view(&self) -> Value {
        json!({"jobs":self.plan.jobs.iter().map(Entry::summary).collect::<Vec<_>>(),"running":self.plan.running,"rate":self.plan.rate})
    }
    pub fn rate(&self) -> u64 {
        self.plan.rate
    }
    pub fn set_rate(&mut self, rate: u64) -> Result<()> {
        ensure!(
            rate == 0 || (1024..=100_000_000_000).contains(&rate),
            "Choose a rate of at least 1 KiB/s or unlimited"
        );
        self.commit(Plan {
            rate,
            ..self.plan.clone()
        })
    }
    pub fn add(&mut self, mut job: Entry) -> Result<()> {
        ensure!(
            !self.plan.jobs.iter().any(|e| e.source == job.source
                && e.dest == job.dest
                && e.indices == job.indices
                && e.fingerprint == job.fingerprint),
            "This selection is already queued"
        );
        let mut next = self.plan.clone();
        next.serial = next.serial.checked_add(1).context("Job ID overflow")?;
        job.id = next.serial;
        next.jobs.push(job);
        self.commit(next)
    }
    pub fn entry(&self, id: u64) -> Result<&Entry> {
        self.plan
            .jobs
            .iter()
            .find(|j| j.id == id)
            .context("Job is no longer queued")
    }
    pub fn edit(&mut self, id: u64, action: &str) -> Result<()> {
        let mut next = self.plan.clone();
        let i = next
            .jobs
            .iter()
            .position(|j| j.id == id)
            .context("Job is no longer queued")?;
        let first = usize::from(self.active.is_some());
        ensure!(i >= first, "Stop the active job before changing it");
        match action {
            "remove" => {
                next.jobs.remove(i);
            }
            "up" if i > first => next.jobs.swap(i, i - 1),
            "down" if i + 1 < next.jobs.len() => next.jobs.swap(i, i + 1),
            _ => bail!("Cannot move this job"),
        }
        next.running = self.active.is_some() && self.plan.running;
        self.commit(next)
    }
    pub fn begin(&mut self, id: u64) -> Result<Entry> {
        ensure!(self.active.is_none(), "A job is already active");
        let job = self.plan.jobs.first().context("Queue is empty")?.clone();
        ensure!(job.id == id, "Queue order changed");
        self.commit(Plan {
            running: true,
            ..self.plan.clone()
        })?;
        self.active = Some(id);
        Ok(job)
    }
    pub fn set_running(&mut self, running: bool) -> Result<()> {
        ensure!(!running || self.active.is_some(), "No active download");
        self.commit(Plan {
            running,
            ..self.plan.clone()
        })
    }
    pub fn finish(&mut self, success: bool) -> Result<()> {
        ensure!(self.active.take().is_some(), "No active download");
        let mut next = self.plan.clone();
        if success {
            next.jobs.remove(0);
        } else {
            next.running = false
        }
        self.commit(next)
    }
}
