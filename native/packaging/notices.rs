use super::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// Collect notices for the target's resolved dependencies. A single catalog
/// shares identical license texts, avoiding thousands of small installed files.
pub fn collect(
    meta: &Value,
    stage: &Path,
    static_licenses: &Path,
    repo: &Path,
    os: &str,
) -> Result<()> {
    let dir = stage.join("licenses");
    fs::create_dir_all(&dir)?;
    fs::copy(repo.join("LICENSE"), stage.join("LICENSE"))?;
    fs::copy(
        repo.join("THIRD_PARTY_NOTICES.md"),
        stage.join("THIRD_PARTY_NOTICES.md"),
    )?;
    for path in [
        "public/licenses/Inter-OFL-1.1.txt",
        "python/caelum/data/Silero-LICENSE.txt",
        "native/assets/runtimes.json",
    ] {
        fs::copy(
            repo.join(path),
            dir.join(Path::new(path).file_name().unwrap()),
        )?;
    }
    if os == "linux" {
        fs::copy(
            repo.join("native/assets/NotoSans-OFL-1.1.txt"),
            dir.join("NotoSans-OFL-1.1.txt"),
        )?;
    }
    let mut sources = BTreeMap::new();
    for folder in [static_licenses, Path::new("packaging/notices")] {
        for path in files(folder)? {
            if os != "linux" && path.starts_with(folder.join("linux")) {
                continue;
            }
            sources.insert(
                path.strip_prefix(folder)?
                    .to_string_lossy()
                    .replace('\\', "/"),
                path,
            );
        }
    }
    let mut native = File::create(dir.join("speech.txt"))?;
    for (name, source) in sources {
        writeln!(native, "\n=== {name} ===\n")?;
        io::copy(&mut File::open(source)?, &mut native)?;
    }

    let resolve = &meta["resolve"];
    let nodes = resolve["nodes"]
        .as_array()
        .context("Missing Cargo graph.")?
        .iter()
        .map(|node| (node["id"].as_str().unwrap(), node))
        .collect::<BTreeMap<_, _>>();
    let mut pending = vec![resolve["root"].as_str().context("Missing Cargo root.")?];
    let mut selected = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !selected.insert(id) {
            continue;
        }
        let node = nodes.get(id).context("Unresolved Cargo dependency.")?;
        for edge in node["deps"].as_array().unwrap() {
            if edge["dep_kinds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|kind| kind["kind"] != "dev")
            {
                pending.push(edge["pkg"].as_str().unwrap());
            }
        }
    }
    let mut records = vec![];
    let mut texts = BTreeMap::new();
    let supplements: Value = serde_json::from_str(include_str!("cargo/index.json"))?;
    let mut missing = Vec::new();
    for pkg in meta["packages"].as_array().unwrap() {
        if pkg["source"].is_null() || !selected.contains(pkg["id"].as_str().unwrap()) {
            continue;
        }
        let name = pkg["name"].as_str().unwrap();
        let version = pkg["version"].as_str().unwrap();
        let key = format!("{name}-{version}");
        let crate_dir = Path::new(pkg["manifest_path"].as_str().unwrap())
            .parent()
            .unwrap();
        let mut ids = BTreeSet::new();
        let fallback = repo.join("packaging/licenses/cargo").join(&key);
        for root in [crate_dir, fallback.as_path()] {
            if !root.is_dir() {
                continue;
            }
            for f in fs::read_dir(root)? {
                let entry = f?;
                let filename = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if !entry.file_type()?.is_file()
                    || entry.metadata()?.len() > 1_048_576
                    || ![
                        "license",
                        "licence",
                        "copying",
                        "notice",
                        "copyright",
                        "unlicense",
                    ]
                    .iter()
                    .any(|p| filename.starts_with(p))
                {
                    continue;
                }
                let bytes = fs::read(entry.path())?;
                let id = format!("{:x}", Sha256::digest(&bytes));
                ids.insert(id.clone());
                texts.entry(id).or_insert(bytes);
            }
        }
        let supplement = &supplements[&key];
        if ids.is_empty()
            && let Some(filename) = supplement["file"].as_str()
        {
            let bytes = fs::read(Path::new("packaging/cargo").join(filename))?;
            let id = format!("{:x}", Sha256::digest(&bytes));
            ids.insert(id.clone());
            texts.entry(id).or_insert(bytes);
        }
        if ids.is_empty() {
            missing.push(key.clone());
        }
        records.push(serde_json::json!({"name":name,"version":version,"license":pkg["license"],"repository":pkg["repository"],"texts":ids,"supplement":supplement["source"]}));
    }
    ensure!(
        missing.is_empty(),
        "Missing third-party license texts for {}.",
        missing.join(", ")
    );
    println!(
        "{} Rust packages, {} distinct notice texts",
        records.len(),
        texts.len()
    );
    fs::write(
        dir.join("dependencies.json"),
        serde_json::to_vec_pretty(&records)?,
    )?;
    let mut out = File::create(dir.join("rust.txt"))?;
    for (id, bytes) in texts {
        writeln!(out, "\n=== {id} ===\n")?;
        out.write_all(&bytes)?;
    }
    Ok(())
}
