use crate::{archive::Archive, engine::Item};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

struct Row {
    depot: usize,
    file: usize,
    search: String,
    checked: bool,
    highlight: bool,
}
#[derive(Default)]
pub struct Catalog {
    pub archive: Archive,
    rows: Vec<Row>,
    visible: Vec<usize>,
    overlaps: Vec<Vec<usize>>,
    languages: Vec<Vec<usize>>,
    anchor: Option<usize>,
    checkbox_anchor: Option<(usize, bool)>,
    pub platform: String,
    pub systems: Vec<String>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Query {
    pub depot: Option<usize>,
    pub search: String,
    pub only: bool,
    pub platform: String,
    pub skip: bool,
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Action {
    pub kind: String,
    pub id: usize,
    pub from: Option<usize>,
    pub value: bool,
    pub shift: bool,
    pub ctrl: bool,
}

impl Catalog {
    pub fn new(archive: Archive, platform: String) -> Self {
        let mut rows = vec![];
        let mut systems = vec![];
        for (di, d) in archive.depots.iter().enumerate() {
            if d.platform != "Any" && !systems.iter().any(|s| s == d.platform) {
                systems.push(d.platform.to_owned())
            }
            for (fi, f) in d.files.iter().enumerate().filter(|(_, f)| !f.directory()) {
                rows.push(Row {
                    depot: di,
                    file: fi,
                    search: f.path.to_lowercase(),
                    checked: true,
                    highlight: false,
                });
            }
        }
        rows.sort_by(|a, b| (a.depot, &a.search).cmp(&(b.depot, &b.search)));
        // Group destination collisions once. A group can cross depot and page boundaries.
        let mut first = HashMap::new();
        let mut duplicates = HashMap::new();
        for (i, r) in rows.iter().enumerate() {
            let file = &archive.depots[r.depot].files[r.file];
            let key = crate::engine::path_key(&file.path);
            let start = *first.entry(key).or_insert(i);
            if start != i {
                duplicates
                    .entry(start)
                    .or_insert_with(|| vec![start])
                    .push(i);
            }
        }
        let mut overlaps: Vec<_> = duplicates.into_values().collect();
        overlaps.sort_unstable_by_key(|ids| ids[0]);
        let mut languages = Vec::new();
        for group in &overlaps {
            let mut by_os: HashMap<_, Vec<usize>> = HashMap::new();
            for &i in group {
                by_os
                    .entry(archive.depots[rows[i].depot].platform)
                    .or_default()
                    .push(i);
            }
            for ids in by_os.into_values() {
                if ids.len() > 1
                    && ids
                        .iter()
                        .any(|&i| archive.depots[rows[i].depot].language.is_some())
                    && ids
                        .iter()
                        .filter(|&&i| archive.depots[rows[i].depot].language.is_none())
                        .count()
                        <= 1
                {
                    languages.push(ids);
                }
            }
        }
        let auto = platform != "All" && !systems.contains(&platform);
        let platform = if systems.len() > 1 && systems.contains(&platform) {
            platform
        } else {
            "All".into()
        };
        let mut c = Self {
            archive,
            rows,
            systems,
            platform,
            overlaps,
            languages,
            ..Default::default()
        };
        c.select_language_files(None);
        if auto && c.systems.len() > 1 && c.conflict().is_some() {
            let native = if cfg!(target_os = "linux") {
                "Linux"
            } else if cfg!(target_os = "macos") {
                "macOS"
            } else {
                "Windows"
            };
            c.platform = c
                .systems
                .iter()
                .find(|s| *s == native)
                .unwrap_or(&c.systems[0])
                .clone();
        }
        c
    }
    fn select_language_files(&mut self, preferred: Option<usize>) {
        for group in &self.languages {
            let best = group
                .iter()
                .copied()
                .filter(|&i| self.rows[i].checked)
                .min_by_key(|&i| {
                    let d = self.rows[i].depot;
                    if Some(d) == preferred {
                        return 0;
                    }
                    match self.archive.depots[d].language.as_deref() {
                        None => 1,
                        Some("english") => 2,
                        _ => 3,
                    }
                });
            for &i in group {
                self.rows[i].checked = Some(i) == best;
            }
        }
    }
    fn shared_bytes(&self) -> u64 {
        // Several checked rows can describe one identical on-disk file.
        self.overlaps
            .iter()
            .map(|group| {
                let mut active = group
                    .iter()
                    .map(|&i| &self.rows[i])
                    .filter(|r| r.checked && self.includes(r.depot))
                    .map(|r| &self.archive.depots[r.depot].files[r.file]);
                let Some(first) = active.next() else { return 0 };
                active
                    .filter(|f| crate::engine::same_output(first, f))
                    .map(|f| f.size)
                    .sum::<u64>()
            })
            .sum()
    }
    fn conflict(&self) -> Option<Value> {
        for group in &self.overlaps {
            let mut active = group
                .iter()
                .copied()
                .filter(|&i| self.rows[i].checked && self.includes(self.rows[i].depot));
            let Some(first) = active.next() else { continue };
            let file = |i: usize| {
                let r = &self.rows[i];
                &self.archive.depots[r.depot].files[r.file]
            };
            if active
                .clone()
                .any(|i| !crate::engine::same_output(file(first), file(i)))
            {
                let choices:Vec<_>=std::iter::once(first).chain(active).map(|i|{
                    let r=&self.rows[i];let d=&self.archive.depots[r.depot];
                    json!({"index":r.depot,"id":d.id,"os":d.platform,"name":d.name,"size":file(i).size})
                }).collect();
                return Some(json!({"path":file(first).path,"choices":choices}));
            }
        }
        None
    }
    pub fn refresh_rules(&mut self, rules: &crate::platform::Rules) {
        let mut archive = std::mem::take(&mut self.archive);
        crate::platform::apply(&mut archive, rules);
        let mut fresh = Self::new(archive, self.platform.clone());
        // Rules change badges, never the existing manifest sort order.
        for (old, new) in self.rows.iter().zip(&mut fresh.rows) {
            new.checked = old.checked;
        }
        fresh.select_language_files(None);
        *self = fresh;
    }
    fn includes(&self, di: usize) -> bool {
        let os = self.archive.depots[di].platform;
        os == "Any" || self.platform == "All" || self.platform == os
    }
    pub fn change(&mut self, q: Query, a: Action) -> Value {
        if self.systems.len() > 1 && (q.platform == "All" || self.systems.contains(&q.platform)) {
            self.platform = q.platform
        }
        if a.kind != "toggle" {
            self.checkbox_anchor = None;
        }
        match a.kind.as_str() {
            "highlight" => {
                let Some(&idx) = self.visible.get(a.id) else {
                    return Value::Null;
                };
                if !a.ctrl {
                    for r in &mut self.rows {
                        r.highlight = false
                    }
                }
                // Visible positions move when checked-only rows disappear. Keep
                // the anchor as a stable catalog ID, even across virtual pages.
                let start = if a.shift {
                    self.anchor.unwrap_or(idx)
                } else {
                    let start = a
                        .from
                        .and_then(|i| self.visible.get(i))
                        .copied()
                        .unwrap_or(idx);
                    self.anchor = Some(start);
                    start
                };
                if start == idx && !a.shift {
                    self.rows[idx].highlight = !self.rows[idx].highlight;
                } else {
                    for &i in &self.visible {
                        if (start.min(idx)..=start.max(idx)).contains(&i) {
                            self.rows[i].highlight = true;
                        }
                    }
                }
            }
            "all" | "visible" => {
                for &i in &self.visible {
                    if a.kind == "all" {
                        self.rows[i].highlight = true
                    } else {
                        self.rows[i].checked = a.value
                    }
                }
            }
            "toggle" if a.shift && self.checkbox_anchor.is_some() => {
                let (start, value) = self.checkbox_anchor.unwrap();
                if self.visible.binary_search(&a.id).is_ok() {
                    for &i in &self.visible {
                        if (start.min(a.id)..=start.max(a.id)).contains(&i) {
                            self.rows[i].checked = value;
                        }
                    }
                }
            }
            "exclusive" => {
                if self.visible.iter().any(|&i| self.rows[i].highlight) {
                    for i in 0..self.rows.len() {
                        if self.includes(self.rows[i].depot) {
                            self.rows[i].checked =
                                self.rows[i].highlight && self.visible.binary_search(&i).is_ok();
                        }
                    }
                }
            }
            "toggle" | "space" | "group" => {
                if a.kind == "toggle" {
                    if self.visible.binary_search(&a.id).is_err() {
                        return Value::Null;
                    }
                    self.checkbox_anchor = Some((a.id, a.value));
                }
                let group = a.kind != "toggle" || self.rows[a.id].highlight;
                if group {
                    let value = if a.kind == "space" {
                        self.visible
                            .iter()
                            .any(|&i| self.rows[i].highlight && !self.rows[i].checked)
                    } else {
                        a.value
                    };
                    for &i in &self.visible {
                        if self.rows[i].highlight {
                            self.rows[i].checked = value
                        }
                    }
                } else if let Some(r) = self.rows.get_mut(a.id) {
                    r.checked = a.value
                }
            }
            "prefer" => {
                for group in &self.overlaps {
                    if a.id >= self.archive.depots.len()
                        || !self.includes(a.id)
                        || !group
                            .iter()
                            .any(|&i| self.rows[i].depot == a.id && self.rows[i].checked)
                    {
                        continue;
                    }
                    for &i in group {
                        if self.rows[i].depot != a.id && self.includes(self.rows[i].depot) {
                            self.rows[i].checked = false;
                        }
                    }
                }
            }
            "depot" => {
                for r in &mut self.rows {
                    if r.depot == a.id {
                        r.checked = a.value
                    }
                }
            }
            "skip" => {
                let platform = &self.platform;
                for r in &mut self.rows {
                    let depot = &self.archive.depots[r.depot];
                    if depot.redist
                        && (platform == "All"
                            || depot.platform == "Any"
                            || depot.platform == platform)
                    {
                        r.checked = !q.skip
                    }
                }
            }
            _ => {
                self.anchor = None;
                for r in &mut self.rows {
                    r.highlight = false
                }
            }
        }
        let preferred = match a.kind.as_str() {
            "depot" if a.value => Some(a.id),
            "toggle" if a.value => self.rows.get(a.id).map(|r| r.depot),
            "visible" | "group" | "space" | "exclusive" => q.depot,
            _ => None,
        };
        self.select_language_files(preferred);
        let mut totals = vec![(0usize, 0usize, 0u64, 0u64); self.archive.depots.len()];
        let (mut count, mut bytes, mut visible_checked) = (0, 0, 0);
        let mut highlighted = 0;
        let query = q.search.to_lowercase();
        self.visible.clear();
        for (i, r) in self.rows.iter().enumerate() {
            if !self.includes(r.depot) {
                continue;
            }
            let len = self.archive.depots[r.depot].files[r.file].size;
            let total = &mut totals[r.depot];
            total.0 += 1;
            total.2 += len;
            if r.checked {
                total.1 += 1;
                total.3 += len;
                count += 1;
                bytes += len;
            }
            if q.depot.is_none_or(|d| d == r.depot)
                && (!q.only || r.checked)
                && r.search.contains(&query)
            {
                self.visible.push(i);
                visible_checked += r.checked as usize;
                highlighted += r.highlight as usize;
            }
        }
        let depots:Vec<_>=self.archive.depots.iter().enumerate().filter(|(i,_)|self.includes(*i)).map(|(i,d)|{
 let (n,c,b,selected)=totals[i];json!({"index":i,"id":d.id,"name":d.name,"os":d.platform,"inferred":d.inferred,"redist":d.redist,"count":n,"checked":c,"bytes":b,"selected":selected})
 }).collect();
        bytes -= self.shared_bytes();
        let mut redists = depots.iter().filter(|d| d["redist"] == true).peekable();
        let skipped = redists.peek().is_some() && redists.all(|d| d["checked"] == 0);
        json!({"skip":skipped,"conflict":self.conflict(),"depots":depots,"count":count,"bytes":bytes,"matched":self.visible.len(),"visibleChecked":visible_checked,"highlighted":highlighted,"platform":self.platform})
    }
    pub fn page(&self, start: usize, len: usize) -> Vec<Value> {
        self.visible.iter().skip(start).take(len.min(200)).map(|&id|{
 let r=&self.rows[id];let d=&self.archive.depots[r.depot];let f=&d.files[r.file];
 json!({"id":id,"path":f.path,"bytes":f.size,"checked":r.checked,"highlight":r.highlight,"depot":d.id})
 }).collect()
    }
    pub fn selected(&self) -> Vec<Item> {
        let mut included = HashSet::new();
        let mut items: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.checked && self.includes(r.depot))
            .map(|(index, r)| {
                included.insert(r.depot);
                let d = &self.archive.depots[r.depot];
                Item {
                    depot: d.id,
                    index,
                    key: d.key,
                    file: d.files[r.file].clone(),
                }
            })
            .collect();
        for di in included {
            let d = &self.archive.depots[di];
            for f in d.files.iter().filter(|f| f.directory()) {
                items.push(Item {
                    depot: d.id,
                    index: self.rows.len() + items.len(),
                    key: d.key,
                    file: f.clone(),
                })
            }
        }
        items
    }
}

impl Catalog {
    pub fn fingerprint(&self) -> String {
        use prost::Message;
        use sha1::{Digest, Sha1};
        let mut hash = Sha1::new();
        hash.update(self.archive.app.to_le_bytes());
        let mut bytes = Vec::new();
        for d in &self.archive.depots {
            hash.update(d.id.to_le_bytes());
            hash.update((d.files.len() as u64).to_le_bytes());
            for file in &d.files {
                bytes.clear();
                file.encode_length_delimited(&mut bytes)
                    .expect("Vec grows as needed");
                hash.update(&bytes);
            }
        }
        hex::encode(hash.finalize())
    }
    pub fn selection(&self) -> (Vec<usize>, u64) {
        let mut bytes = 0;
        let mut ids = Vec::new();
        for (i, r) in self.rows.iter().enumerate() {
            if r.checked && self.includes(r.depot) {
                bytes += self.archive.depots[r.depot].files[r.file].size;
                ids.push(i)
            }
        }
        (ids, bytes - self.shared_bytes())
    }
    pub fn check_selection(&self, ids: &[usize]) -> anyhow::Result<()> {
        anyhow::ensure!(
            ids.iter().all(|&id| id < self.rows.len()),
            "Invalid file selection"
        );
        crate::engine::check_conflicts(ids.iter().map(|&id| {
            let row = &self.rows[id];
            let depot = &self.archive.depots[row.depot];
            (depot.id, &depot.files[row.file])
        }))
    }
    pub fn restore_selection(&mut self, ids: &[usize]) -> anyhow::Result<()> {
        anyhow::ensure!(
            !ids.is_empty()
                && ids.windows(2).all(|w| w[0] < w[1])
                && ids.last().is_some_and(|&id| id < self.rows.len()),
            "Invalid saved file selection"
        );
        // Older queues included every variant as Any. Only discard an old
        // duplicate if its selected counterpart for the requested OS exists.
        let mut keep = Vec::new();
        let mut covered = HashSet::new();
        let mut excluded = Vec::new();
        let mut selected_counts = vec![0usize; self.archive.depots.len()];
        for &id in ids {
            let row = &self.rows[id];
            let d = &self.archive.depots[row.depot];
            selected_counts[row.depot] += 1;
            let variant = d
                .variant_group
                .map(|owner| (owner, &d.files[row.file].path));
            if self.includes(row.depot) {
                keep.push(id);
                if let Some(v) = variant {
                    covered.insert(v);
                }
            } else {
                excluded.push((row.depot, variant));
            }
        }
        // Whole-depot retries may include extra files exclusive to another
        // OS. Never substitute or add files for a partial selection.
        let mut whole = HashSet::new();
        let mut complete = HashSet::new();
        for (di, d) in self.archive.depots.iter().enumerate() {
            if selected_counts[di] > 0
                && selected_counts[di] == d.files.iter().filter(|f| !f.directory()).count()
            {
                whole.insert(di);
                if self.includes(di) {
                    if let Some(group) = d.variant_group {
                        complete.insert(group);
                    }
                }
            }
        }
        anyhow::ensure!(excluded.iter().all(|(di,v)|v.is_some_and(|k|covered.contains(&k) || (whole.contains(di) && complete.contains(&k.0)))) ,
            "The saved selection includes files for another platform. Remove the job and select its files again.");
        self.check_selection(&keep)?;
        for r in &mut self.rows {
            r.checked = false;
        }
        for id in keep {
            self.rows[id].checked = true;
        }
        Ok(())
    }
}
