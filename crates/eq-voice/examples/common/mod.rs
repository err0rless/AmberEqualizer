//! Wave files for the examples.

use std::path::Path;

use eq_voice::SAMPLE_RATE;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

pub fn read(path: &Path) -> Result<Vec<f32>> {
    let mut wav = hound::WavReader::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let spec = wav.spec();
    if (spec.channels, spec.sample_rate) != (1, SAMPLE_RATE) {
        return Err(format!("{} is not mono at 48 kHz", path.display()).into());
    }
    let samples: std::result::Result<Vec<f32>, _> = match spec.sample_format {
        hound::SampleFormat::Float => wav.samples::<f32>().collect(),
        hound::SampleFormat::Int => {
            let scale = 0.5f32.powi(spec.bits_per_sample as i32 - 1);
            wav.samples::<i32>()
                .map(|x| x.map(|x| x as f32 * scale))
                .collect()
        }
    };
    Ok(samples?)
}
