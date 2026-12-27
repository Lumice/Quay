use depot_workbench::archive::*;
fn main() -> anyhow::Result<()> {
    for path in std::env::args().skip(1) {
        let t = std::time::Instant::now();
        let a = read(path.as_ref())?;
        println!(
            "{} {:.2?} {} depots {} files {} warnings",
            a.name,
            t.elapsed(),
            a.depots.len(),
            a.depots
                .iter()
                .map(|d| d.files.iter().filter(|f| !f.directory()).count())
                .sum::<usize>(),
            a.warnings.len()
        );
        for w in a.warnings.iter().take(2) {
            println!("{w}")
        }
        for d in a.depots.iter().take(14) {
            println!(
                "{} {} {} {} {} {}",
                d.id,
                d.name,
                d.platform,
                d.inferred,
                d.redist,
                d.files.len()
            );
        }
        let mut files: Vec<_> = a
            .depots
            .iter()
            .flat_map(|d| d.files.iter().map(move |f| (d.id, f)))
            .filter(|(_, f)| f.size > 0 && !f.chunks.is_empty())
            .collect();
        files.sort_by_key(|(_, f)| f.size);
        for (id, f) in files
            .iter()
            .take(3)
            .chain(files.iter().filter(|(_, f)| f.chunks.len() > 1).take(1))
        {
            println!("{} {} {} {}", id, f.path, f.size, f.chunks.len());
        }
    }
    Ok(())
}
