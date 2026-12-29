//! The networks that are part of the program. Its users have to be told who made
//! them: `models/README.md` is written for that.

pub(crate) static DENOISER_SMALL: &[u8] = include_bytes!("../models/dpdfnet2.bin");
pub(crate) static DENOISER_LARGE: &[u8] = include_bytes!("../models/dpdfnet8.bin");
pub(crate) static EXTRACTOR: &[u8] = include_bytes!("../models/voxlock-a35.bin");
pub(crate) static SPEAKER: &[u8] = include_bytes!("../models/ecapa.bin");
