//! Match the reference's float32 mel projection. Changing accumulation
//! order can change the winning beam, even if only a single bit differs.
use super::BINS;
use anyhow::{Context, Result};
use libloading::Library;
use std::sync::OnceLock;

// These exact OpenBLAS builds export CBLAS with 64-bit matrix dimensions.
// The three CBLAS layout/transpose enum arguments remain C ints.
type Sgemm = unsafe extern "C" fn(
    i32,
    i32,
    i32,
    i64,
    i64,
    i64,
    f32,
    *const f32,
    i64,
    *const f32,
    i64,
    f32,
    *mut f32,
    i64,
);
const ROW_MAJOR: i32 = 101;
const NO_TRANS: i32 = 111;
const TRANS: i32 = 112;

pub(super) struct Projection {
    gemm: Sgemm,
    _library: Library,
}

impl Projection {
    pub(super) fn get() -> Result<&'static Self> {
        // Load only for Whisper. Retain the handle while any model can
        // use the function pointer, including after an idle unload.
        static KERNEL: OnceLock<Result<Projection, String>> = OnceLock::new();
        KERNEL
            .get_or_init(|| Self::load().map_err(|e| e.to_string()))
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    fn load() -> Result<Self> {
        let exe = std::env::current_exe()?;
        let dir = exe.parent().context("Missing application directory.")?;
        // Cargo tests run outside the staged application. Release code
        // never accepts a search path from the environment.
        #[cfg(test)]
        let fixture = std::env::var_os("CAELUM_TEST_RUNTIME").map(std::path::PathBuf::from);
        #[cfg(test)]
        let dir = fixture.as_deref().unwrap_or(dir);
        let path = crate::blas::verified_path(dir)?;
        // SAFETY: The verified library has the ILP64 CBLAS ABI above. A
        // single projection thread avoids competing with the decoder.
        unsafe {
            let library = Library::new(path)?;
            let threads =
                library.get::<unsafe extern "C" fn(i32)>(b"scipy_openblas_set_num_threads64_\0")?;
            let gemm = *library.get::<Sgemm>(b"scipy_cblas_sgemm64_\0")?;
            threads(1);
            Ok(Self {
                gemm,
                _library: library,
            })
        }
    }

    pub(super) fn apply(
        &self,
        filters: &[[f32; BINS]],
        spectra: &[[f32; BINS]],
        output: &mut [f32],
    ) {
        let bands = filters.len();
        let frames = spectra.len();
        assert!(bands > 0 && frames > 0);
        assert_eq!(bands.checked_mul(frames), Some(output.len()));
        // SAFETY: Each fixed-width row has BINS contiguous values. A is
        // bands × BINS and B is frames × BINS. C is a disjoint, writable
        // bands × frames matrix. The transposed B view requires no copy.
        unsafe {
            (self.gemm)(
                ROW_MAJOR,
                NO_TRANS,
                TRANS,
                bands as i64,
                frames as i64,
                BINS as i64,
                1.,
                filters.as_ptr().cast(),
                BINS as i64,
                spectra.as_ptr().cast(),
                BINS as i64,
                0.,
                output.as_mut_ptr(),
                frames as i64,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_and_frames_are_not_interchanged() {
        let mut filters = [[0.; BINS]; 2];
        filters[0][0] = 1.;
        filters[1][BINS - 1] = 0.5;
        let mut frames = [[0.; BINS]; 3];
        for (i, frame) in frames.iter_mut().enumerate() {
            frame[0] = (i + 1) as f32;
            frame[BINS - 1] = 2. * (i + 4) as f32;
        }
        let mut result = [0.; 6];
        Projection::get()
            .unwrap()
            .apply(&filters, &frames, &mut result);
        assert_eq!(result, [1., 2., 3., 4., 5., 6.]);
    }
}
