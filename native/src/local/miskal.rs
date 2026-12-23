use crate::{audio::RATE, models::Model};
use anyhow::{Context, Result, ensure};
use lct_engine::{
    kernels,
    lmdec::{self, LmOpts},
    model::{Kernel, Model as AcousticModel},
    spm::Spm,
    tlm::Tlm,
};
use std::path::Path;

pub(super) struct Miskal {
    model: AcousticModel,
    tokenizer: Spm,
    options: LmOpts,
}

impl Miskal {
    pub(super) fn load(entry: &Model, dir: &Path, threads: usize) -> Result<Self> {
        let path = |role| {
            entry
                .file(dir, role)?
                .into_os_string()
                .into_string()
                .ok()
                .context("Miskal requires a UTF-8 model path.")
        };
        kernels::set_threads(threads);
        let mut model = AcousticModel::load_with(&path("model")?, Kernel::Int8, false)
            .map_err(anyhow::Error::msg)?;
        ensure!(
            model.cfg.sample_rate == RATE && model.rnnt.is_some(),
            "Incompatible Miskal model."
        );
        model.fb_skip = 1e-4;
        let tokenizer = Spm::load(&path("tokenizer")?).map_err(anyhow::Error::msg)?;
        let options = if entry.files.iter().any(|file| file.role == "lm") {
            let lm = Tlm::read(&path("lm")?, Kernel::Int8).map_err(anyhow::Error::msg)?;
            ensure!(
                lm.cfg.vocab == model.cfg.vocab_size,
                "Incompatible Miskal vocabulary."
            );
            model.xlm = Some(lm);
            LmOpts::en()
        } else {
            // Upstream's English acoustic-only preset keeps the English beam
            // and CTC settings but disables external LM scoring and insertion bonus.
            LmOpts {
                lm_weight: 0.,
                ins_bonus: 0.,
                ..LmOpts::en()
            }
        };
        Ok(Self {
            model,
            tokenizer,
            options,
        })
    }

    pub(super) fn decode(&self, samples: &[f32]) -> String {
        let ids = lmdec::decode(&self.model, self.model.xlm.as_ref(), samples, &self.options);
        self.tokenizer.decode(&ids)
    }
}

#[cfg(test)]
mod tests {
    use crate::models;

    #[test]
    fn english_variants_use_cpu_and_only_lm_downloads_the_language_model() {
        let base = models::find("miskal-en").unwrap();
        let lm = models::find("miskal-en-lm").unwrap();
        for entry in [base, lm] {
            assert_eq!(entry.runtime, "miskal");
            assert!(!entry.supports_cuda_worker());
            assert_eq!(entry.languages, ["en"]);
            assert!(!entry.auto_language);
            assert!(!entry.retired());
            assert_eq!(entry.download_bytes, entry.disk_bytes);
        }
        assert_eq!(base.files.len(), 2);
        assert_eq!(lm.files.len(), 3);
        for role in ["model", "tokenizer"] {
            let hash = |entry: &models::Model| {
                entry
                    .files
                    .iter()
                    .find(|f| f.role == role)
                    .unwrap()
                    .sha256
                    .clone()
            };
            assert_eq!(hash(base), hash(lm));
        }
        assert_eq!(lm.files[2].role, "lm");
    }
}
