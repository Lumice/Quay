use crate::codec::{self, Key};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use prost::Message;
use rayon::prelude::*;
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Cursor, Read},
    path::Path,
    sync::LazyLock,
};

#[derive(Clone, Message)]
pub struct Chunk {
    #[prost(bytes, tag = "1")]
    pub id: Vec<u8>,
    #[prost(fixed32, tag = "2")]
    pub sum: u32,
    #[prost(uint64, tag = "3")]
    pub offset: u64,
    #[prost(uint32, tag = "4")]
    pub size: u32,
    #[prost(uint32, tag = "5")]
    pub packed: u32,
}
#[derive(Clone, Message)]
pub struct File {
    #[prost(string, tag = "1")]
    pub path: String,
    #[prost(uint64, tag = "2")]
    pub size: u64,
    #[prost(uint32, tag = "3")]
    pub flags: u32,
    #[prost(bytes, tag = "5")]
    pub hash: Vec<u8>,
    #[prost(message, repeated, tag = "6")]
    pub chunks: Vec<Chunk>,
    #[prost(string, tag = "7")]
    pub link: String,
}
impl File {
    pub fn directory(&self) -> bool {
        self.flags & 64 != 0 || (self.flags & 512 == 0 && self.size == 0 && self.hash == [0; 20])
    }
    pub fn symlink(&self) -> bool {
        self.flags & 512 != 0
    }
}
#[derive(Clone, Message)]
struct Payload {
    #[prost(message, repeated, tag = "1")]
    files: Vec<File>,
}
#[derive(Clone, Message)]
struct Metadata {
    #[prost(uint32, tag = "1")]
    id: u32,
    #[prost(bool, tag = "4")]
    encrypted: bool,
}
#[derive(Default)]
pub struct Depot {
    pub id: u32,
    pub name: String,
    pub key: Option<Key>,
    pub files: Vec<File>,
    pub platform: &'static str,
    pub inferred: bool,
    pub redist: bool,
    pub section: u8,
    pub variant_group: Option<u32>,
    pub language: Option<String>,
}
#[derive(Default)]
pub struct Archive {
    pub name: String,
    pub app: u32,
    pub depots: Vec<Depot>,
    pub warnings: Vec<String>,
}
#[derive(Default)]
struct Lua {
    app: u32,
    name: String,
    keys: HashMap<u32, Key>,
    labels: HashMap<u32, (String, u8)>,
    dlc_owners: HashMap<u32, u32>,
}
fn lua(text: &str) -> Result<Lua> {
    let mut info = Lua::default();
    let add = Regex::new(
        r#"(?i)^addappid\(\s*(\d+)\s*(?:,\s*1\s*,\s*"([a-f0-9]{64})"\s*)?\)\s*(?:--\s*(.*))?"#,
    )?;
    let suffix = Regex::new(r"(?i)\s*(?:\(Shared from App \d+\)|(?:-\s*)?Depot \d+)$")?;
    let mut header = "";
    let mut section = 0;
    let mut dlc = None;
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if let Some(comment) = line.strip_prefix("--") {
            let upper = comment.to_uppercase();
            if upper.contains("MAIN APP") {
                section = 0;
                dlc = None;
                header = ""
            } else if upper.contains("SHARED DEPOTS") {
                section = 1;
                dlc = None;
                header = ""
            } else if upper.contains("DLCS WITH") {
                section = 2;
                dlc = None;
                header = ""
            } else if let Some((name, rest)) = comment.split_once("(AppID:") {
                dlc = rest
                    .split_once(')')
                    .and_then(|(id, _)| id.trim().parse::<u32>().ok());
                header = name.trim();
                section = 2
            }
            continue;
        }
        let Some(c) = add.captures(line) else {
            continue;
        };
        let id = c[1].parse()?;
        if info.app == 0 {
            info.app = id
        }
        if let Some(owner) = dlc.filter(|&owner| owner != id) {
            info.dlc_owners.insert(id, owner);
        }
        if let Some(key) = c.get(2) {
            let mut k = [0; 32];
            hex::decode_to_slice(key.as_str(), &mut k)?;
            info.keys.insert(id, k);
        }
        let label = suffix.replace(c.get(3).map_or("", |s| s.as_str()).trim(), "");
        if info.name.is_empty() && !label.is_empty() {
            info.name = label.to_string()
        }
        let label = if label.is_empty() { header } else { &label };
        let game = info.name.replace(['®', '™'], "");
        let trimmed = label
            .strip_prefix(&info.name)
            .or_else(|| label.strip_prefix(&game))
            .unwrap_or(label)
            .trim_start_matches([' ', '-', '–', ':']);
        let entry = info.labels.entry(id).or_insert((String::new(), section));
        if entry.0.is_empty() {
            entry.0 = trimmed.to_owned()
        }
    }
    Ok(info)
}
pub fn safe(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty() && !path.contains(['\0', ':', '\\']) && !path.starts_with('/'),
        "Unsafe path {path:?}"
    );
    for part in path.split('/') {
        let stem = part.split('.').next().unwrap().trim().to_ascii_uppercase();
        ensure!(
            !matches!(part, "" | "." | "..")
                && !part.ends_with(['.', ' '])
                && !matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "NUL" | "AUX" | "CONIN$" | "CONOUT$"
                )
                && !(stem.len() == 4
                    && (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem.as_bytes()[3].is_ascii_digit()),
            "Unsafe path {path:?}"
        );
    }
    Ok(())
}
fn section<'a>(input: &mut &'a [u8], magic: u32) -> Result<&'a [u8]> {
    ensure!(
        input.len() >= 8 && input[..4] == magic.to_le_bytes(),
        "Invalid manifest header"
    );
    let n = u32::from_le_bytes(input[4..8].try_into()?) as usize;
    let data = input.get(8..8 + n).context("Truncated manifest")?;
    *input = &input[8 + n..];
    Ok(data)
}
const MAX: u64 = 128 << 20;
fn limited(r: impl Read) -> Result<Vec<u8>> {
    let mut buf = vec![];
    r.take(MAX + 1).read_to_end(&mut buf)?;
    ensure!(buf.len() as u64 <= MAX, "Manifest too large");
    Ok(buf)
}
fn manifest(mut data: Vec<u8>, info: &Lua) -> Result<Depot> {
    if data.starts_with(b"PK") {
        let mut z = zip::ZipArchive::new(Cursor::new(data))?;
        data = limited(z.by_index(0)?)?;
    }
    let mut input = data.as_slice();
    let payload = section(&mut input, 0x71F617D0)?;
    let m = Metadata::decode(section(&mut input, 0x1F4812BE)?)?;
    let key = info.keys.get(&m.id).copied();
    let mut files = Payload::decode(payload)?.files;
    let decode = |s: &str| -> Result<String> {
        let raw = if m.encrypted {
            let mut buf = STANDARD.decode(s.trim_end_matches('\0'))?;
            String::from_utf8(
                codec::decrypt(
                    key.as_ref().context(
                        "Missing depot key. Open the matching Lua alongside the manifest.",
                    )?,
                    &mut buf,
                )?
                .to_vec(),
            )?
        } else {
            s.to_owned()
        };
        Ok(raw
            .trim_end_matches(['\0', ' ', '\r', '\n', '\t'])
            .replace('\\', "/"))
    };
    for f in &mut files {
        ensure!(f.size <= (1u64 << 50), "Implausible file size");
        f.path = decode(&f.path)?;
        if f.directory() {
            f.path = f.path.trim_end_matches('/').to_owned()
        }
        safe(&f.path)?;
        if f.symlink() {
            f.link = decode(&f.link)?;
            safe(&f.link)?;
        }
    }
    let (name, section) = info.labels.get(&m.id).cloned().unwrap_or_default();
    let redist = name.to_lowercase().contains("redist")
        || (!files.is_empty()
            && files
                .iter()
                .filter(|f| !f.directory())
                .all(|f| f.path.to_ascii_lowercase().starts_with("_commonredist/")));
    Ok(Depot {
        id: m.id,
        name,
        files,
        key,
        section,
        redist,
        ..Default::default()
    })
}
fn classify(files: &[File]) -> &'static str {
    static SO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.so(\.\d+)*$").unwrap());
    let (mut w, mut l, mut m) = (0, 0, 0);
    for f in files.iter().filter(|f| !f.directory()) {
        let p = f.path.to_ascii_lowercase();
        if p.contains(".app/") || p.contains(".framework/") || p.ends_with(".dylib") {
            m += 1;
            continue;
        }
        match p.rsplit('.').next().unwrap() {
            "exe" | "msi" | "sys" | "bat" | "cmd" | "ps1" | "com" => w += 1,
            "x86" | "x86_64" | "sh" | "appimage" | "elf" => l += 1,
            _ if SO.is_match(&p) => l += 1,
            _ => {}
        }
    }
    if m > 0 && m >= w + l {
        "macOS"
    } else if w > 0 && w >= 4 * l {
        "Windows"
    } else if l > 0 && l >= 4 * w {
        "Linux"
    } else if l + w > 0 {
        "Any"
    } else {
        ""
    }
}
fn roots(d: &Depot) -> impl Iterator<Item = String> + '_ {
    d.files
        .iter()
        .filter(|f| !f.directory())
        .filter_map(|f| f.path.split_once('/').map(|x| x.0.to_lowercase()))
}
fn catalog(archive: &mut Archive, info: &Lua, cache: Option<&Path>) {
    for d in &mut archive.depots {
        d.platform = classify(&d.files);
        d.variant_group = info.dlc_owners.get(&d.id).copied();
        if d.platform.is_empty() {
            if let Some((_, suffix)) = d.name.rsplit_once('(') {
                d.platform = suffix
                    .strip_suffix(')')
                    .and_then(crate::platform::os)
                    .unwrap_or("");
                d.inferred = !d.platform.is_empty();
            }
        }
    }
    crate::platform::resolve(archive, cache);
    let mut owners: HashMap<String, HashSet<&str>> = HashMap::new();
    for d in &mut archive.depots {
        if !matches!(d.platform, "" | "Any") {
            for root in roots(d) {
                owners.entry(root).or_default().insert(d.platform);
            }
        }
    }
    for d in &mut archive.depots {
        if d.platform.is_empty() {
            let matches: HashSet<_> = roots(d)
                .filter_map(|r| owners.get(&r))
                .flatten()
                .copied()
                .collect();
            d.inferred = matches.len() == 1;
            d.platform = if d.inferred {
                matches.into_iter().next().unwrap()
            } else {
                "Any"
            };
        }
        if d.name.is_empty() {
            d.name = if d.section == 0 && !d.inferred && d.platform != "Any" && !d.redist {
                archive.name.clone()
            } else {
                format!("Depot {}", d.id)
            }
        }
    }
    archive.depots.sort_by_key(|d| (d.redist, d.section, d.id));
}
pub fn read(path: &Path) -> Result<Archive> {
    read_with_cache(path, None)
}
pub fn read_with_cache(path: &Path, cache: Option<&Path>) -> Result<Archive> {
    let mut parts = vec![];
    let mut text = String::new();
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    match ext.as_str() {
        "zip" => {
            let mut z = zip::ZipArchive::new(fs::File::open(path)?)?;
            let mut total = 0;
            for i in 0..z.len() {
                let mut f = z.by_index(i)?;
                let name = f.name().to_owned();
                if !name.to_lowercase().ends_with(".manifest")
                    && !name.to_lowercase().ends_with(".lua")
                {
                    continue;
                }
                let buf = limited(&mut f)?;
                total += buf.len();
                ensure!(total <= 256 << 20, "Archive too large");
                if name.to_lowercase().ends_with(".lua") {
                    text.push_str(std::str::from_utf8(&buf)?);
                    text.push('\n')
                } else {
                    parts.push((name, buf))
                }
            }
        }
        "lua" | "manifest" => {
            if ext == "lua" {
                text = String::from_utf8(limited(fs::File::open(path)?)?)?
            } else {
                parts.push((path.display().to_string(), limited(fs::File::open(path)?)?))
            }
            let keys = lua(&text)?.keys;
            let id = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .split('_')
                .next()
                .unwrap()
                .parse::<u32>()
                .ok();
            let mut total = 0;
            for e in fs::read_dir(dir)? {
                let e = e?;
                if !e.file_type()?.is_file() {
                    continue;
                }
                let name = e.file_name().to_string_lossy().to_string();
                if ext == "manifest"
                    && name.to_ascii_lowercase().ends_with(".lua")
                    && e.metadata()?.len() < 4 << 20
                {
                    let Ok(t) = fs::read_to_string(e.path()) else {
                        continue;
                    };
                    if id.is_some_and(|id| lua(&t).is_ok_and(|l| l.keys.contains_key(&id))) {
                        text = t;
                        break;
                    }
                } else if ext == "lua"
                    && name.to_ascii_lowercase().ends_with(".manifest")
                    && name
                        .split('_')
                        .next()
                        .and_then(|s| s.parse::<u32>().ok())
                        .is_some_and(|n| keys.contains_key(&n))
                {
                    let buf = limited(fs::File::open(e.path())?)?;
                    total += buf.len();
                    ensure!(total <= 256 << 20, "Manifest set too large");
                    parts.push((name, buf));
                }
            }
        }
        _ => bail!("Choose a .zip, .lua or .manifest file"),
    }
    let info = lua(&text)?;
    let mut a = Archive {
        app: info.app,
        name: if info.name.is_empty() {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string()
        } else {
            info.name.clone()
        },
        ..Default::default()
    };
    for r in parts
        .into_par_iter()
        .map(|(name, data)| manifest(data, &info).with_context(|| name))
        .collect::<Vec<_>>()
    {
        match r {
            Ok(d) => a.depots.push(d),
            Err(e) => a.warnings.push(format!("{e:#}")),
        }
    }
    ensure!(
        !a.depots.is_empty(),
        "No readable manifests. Place matching Lua and manifest files together. {}",
        a.warnings.join("\n")
    );
    catalog(&mut a, &info, cache);
    Ok(a)
}
