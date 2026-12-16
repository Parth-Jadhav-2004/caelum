//! Catalog maintenance and repair. Pinning is read-only with respect to the
//! catalog and the installed models. It reports new hashes for manual review.
use super::*;
use reqwest::blocking::Client;

pub(super) fn source_url(url: &str) -> Result<String> {
    let Some(path) = url.strip_prefix("https://huggingface.co/") else {
        return Ok(url.into());
    };
    let Ok(base) = std::env::var("HF_ENDPOINT") else {
        return Ok(url.into());
    };
    let parsed = reqwest::Url::parse(&base).context("Invalid HF_ENDPOINT.")?;
    ensure!(
        parsed.scheme() == "https"
            && parsed.host_str().is_some()
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.query().is_none()
            && parsed.fragment().is_none(),
        "HF_ENDPOINT must use HTTPS without credentials."
    );
    Ok(format!("{}/{path}", base.trim_end_matches('/')))
}

impl Model {
    pub fn verify(&self, p: &Profile) -> Result<Value> {
        let _lock = self.lock(p)?;
        let dir = self.path(p);
        ensure!(!dir.is_symlink(), "Invalid model folder.");
        let before = stats(&dir, self).ok();
        let bad = self
            .files
            .iter()
            .filter(|w| !matches(&dir.join(&w.path), w.bytes, &w.sha256, true))
            .map(|w| &w.path)
            .collect::<Vec<_>>();
        if !bad.is_empty() {
            // Keep the matching receipt as proof that a repair download can
            // replace this directory. Invalidate its fast path even if the
            // corrupted file still has its original length and timestamps.
            let path = dir.join("receipt.json");
            if regular(&path) {
                let mut receipt: Value = read_receipt(&path, 1_048_576)?;
                if receipt["id"] == self.id {
                    receipt["file_stats"] = Value::Null;
                    crate::profile::write_private(&path, &serde_json::to_vec(&receipt)?)?;
                }
            }
        } else if let Some(stats_before) = before
            && stats_before == stats(&dir, self)?
        {
            let path = dir.join("receipt.json");
            if regular(&path) {
                let mut receipt: Value = read_receipt(&path, 1_048_576)?;
                if receipt["id"] == self.id
                    && receipt["revision"] == self.revision
                    && receipt["catalog_version"] == CATALOG.version
                    && receipt["files"] == json!(self.files)
                {
                    receipt["file_stats"] = stats_before;
                    receipt["verified_at"] = json!(Utc::now().to_rfc3339());
                    crate::profile::write_private(&path, &serde_json::to_vec(&receipt)?)?;
                }
            }
        }
        Ok(json!({"ok":bad.is_empty() && self.installed(p,false),"bad_files":bad}))
    }

    pub fn pin(&self) -> Result<Value> {
        let client = Client::builder()
            .https_only(true)
            .timeout(Duration::from_secs(3600))
            .connect_timeout(Duration::from_secs(10))
            .build()?;
        let mut last = anyhow::anyhow!("This model has no source.");
        for source in &self.sources {
            match self.inspect_source(&client, source) {
                Ok(data) => return Ok(data),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
    fn inspect_source(&self, client: &Client, source: &Source) -> Result<Value> {
        let mut result = json!({"id":self.id,"revision":self.revision,"source":source});
        let mut files = Vec::new();
        match source {
            Source::Files { base } => {
                for expected in &self.files {
                    let url = source_url(&format!("{base}{}", expected.path))?;
                    let file = fetch(client, &url)?;
                    files.push(measure_file(file, expected)?);
                }
            }
            Source::Archive {
                url, bytes, strip, ..
            } => {
                let mut temp = tempfile::tempfile()?;
                let (count, digest) =
                    measure(fetch(client, &source_url(url)?)?, *bytes * 2, &mut temp)?;
                result["archive"] = json!({"bytes":count,"sha256":digest});
                std::io::Seek::rewind(&mut temp)?;
                let decoder = bzip2::read::BzDecoder::new(BufReader::new(temp));
                // Bound the *expanded* stream as well as individual members.
                let mut archive = tar::Archive::new(decoder.take(self.disk_bytes * 2 + 64_000_000));
                let mut seen = HashSet::new();
                for item in archive.entries()? {
                    let item = item?;
                    let name = item.path()?;
                    ensure!(
                        name.components()
                            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
                        "Invalid archive path."
                    );
                    if item.header().entry_type().is_dir() {
                        continue;
                    }
                    ensure!(
                        item.header().entry_type().is_file(),
                        "Unexpected model link or device."
                    );
                    let name = name.components().skip(*strip).collect::<PathBuf>();
                    let Some(expected) = self.files.iter().find(|w| name == Path::new(&w.path))
                    else {
                        continue;
                    };
                    ensure!(seen.insert(&expected.path), "Repeated model file.");
                    files.push(measure_file(item, expected)?);
                }
                ensure!(
                    seen.len() == self.files.len(),
                    "The source is missing catalog files."
                );
            }
        }
        result["files"] = Value::Array(files);
        Ok(result)
    }
}
fn fetch(client: &Client, url: &str) -> Result<reqwest::blocking::Response> {
    let response = client
        .get(url)
        .header(header::ACCEPT_ENCODING, "identity")
        .send()
        .map_err(|_| anyhow::anyhow!("Could not read model source."))?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "The model source returned HTTP {}.",
        response.status().as_u16()
    );
    Ok(response)
}
fn measure_file(reader: impl Read, expected: &Weight) -> Result<Value> {
    let (count, digest) = measure(reader, expected.bytes * 2 + 1_000_000, std::io::sink())?;
    Ok(json!({"path":expected.path,"role":expected.role,"bytes":count,"sha256":digest}))
}
fn measure(mut stream: impl Read, limit: u64, mut out: impl Write) -> Result<(u64, String)> {
    let mut buf = vec![0; 128 * 1024];
    let mut hash = Sha256::new();
    let mut count = 0;
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        ensure!(count <= limit, "Source exceeds the pinning limit.");
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])?;
    }
    Ok((count, format!("{:x}", hash.finalize())))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_valid_receipt_prefix_cannot_hide_trailing_data() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("receipt.json");
        fs::write(&path, b"{}").unwrap();
        assert_eq!(read_receipt::<Value>(&path, 2).unwrap(), json!({}));
        fs::write(&path, b"{} ").unwrap();
        assert!(read_receipt::<Value>(&path, 2).is_err());
    }

    #[test]
    fn read_only_pinning_enforces_limits() {
        let mut output = vec![];
        let (size, hash) = measure(&b"abc"[..], 3, &mut output).unwrap();
        assert_eq!(output, b"abc");
        assert_eq!(size, 3);
        assert_eq!(
            hash,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(measure(&b"over"[..], 3, std::io::sink()).is_err());
    }
    #[test]
    fn only_valid_hashes_can_refresh_cached_times() {
        let root = tempfile::tempdir().unwrap();
        let profile = Profile::open(Some(root.path().to_owned())).unwrap();
        let mut model: Model = serde_json::from_value(
            serde_json::from_str::<Value>(include_str!(
                "../../../python/caelum/model_catalog.json"
            ))
            .unwrap()["models"][0]
                .take(),
        )
        .unwrap();
        let path = model.path(&profile);
        private_dir(&path).unwrap();
        let payload = path.join("test.bin");
        fs::write(&payload, b"abc").unwrap();
        model.files = vec![Weight {
            role: "model".into(),
            bytes: 3,
            path: "test.bin".into(),
            sha256: sha256(&payload).unwrap(),
        }];
        let receipt = json!({"id":model.id,"revision":model.revision,"catalog_version":CATALOG.version,"files":model.files,"file_stats":{}});
        crate::profile::write_private(
            &path.join("receipt.json"),
            &serde_json::to_vec(&receipt).unwrap(),
        )
        .unwrap();
        assert!(!model.installed(&profile, false));
        assert_eq!(model.verify(&profile).unwrap()["ok"], true);
        assert!(model.installed(&profile, true));
        fs::write(&payload, b"abcX").unwrap();
        assert_eq!(
            model.verify(&profile).unwrap()["bad_files"],
            json!(["test.bin"])
        );
        assert!(!model.installed(&profile, true));
    }
}
