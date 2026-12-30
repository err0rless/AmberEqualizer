//! Reads sound files with Media Foundation, which knows MP3, AAC, WAV and more.

use std::ffi::c_void;
use std::path::Path;
use std::slice;

use eq_core::{Resampler, tr};
use windows::Win32::Foundation::{ERROR_MOD_NOT_FOUND, ERROR_PROC_NOT_FOUND};
use windows::Win32::Media::MediaFoundation::{
    IMFSourceReader, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION,
    MFAudioFormat_Float, MFMediaType_Audio, MFSTARTUP_LITE,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{HRESULT, HSTRING, Interface, PCSTR, PCWSTR, Result, s, w};

use crate::RATE;
use crate::wasapi::Com;

type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Open = unsafe extern "system" fn(PCWSTR, *mut c_void, *mut *mut c_void) -> HRESULT;

/// Reads the start of a sound file as mono 48 kHz audio. The error is a message for the
/// user.
pub fn read(path: &Path, seconds: f32) -> std::result::Result<Vec<f32>, String> {
    decode(path, seconds).map_err(|e| {
        tr!(
            "소리 파일을 읽지 못했습니다: {}",
            "Couldn't read the sound file: {}",
            e.message()
        )
    })
}

/// # Safety
/// The function has to be of this type.
unsafe fn function<T: Copy>(library: PCWSTR, name: PCSTR) -> Result<T> {
    const { assert!(size_of::<T>() == size_of::<usize>()) };
    // SAFETY: plain calls, and the library stays loaded. The caller knows the type.
    unsafe {
        let library = LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32)
            .map_err(|_| ERROR_MOD_NOT_FOUND)?;
        let address = GetProcAddress(library, name).ok_or(ERROR_PROC_NOT_FOUND)?;
        Ok(std::mem::transmute_copy(&address))
    }
}

/// Some editions of Windows lack Media Foundation. The app would not even start there if it
/// was linked to it.
fn open(path: &Path) -> Result<IMFSourceReader> {
    let path = HSTRING::from(path);
    let mut reader = std::ptr::null_mut();
    // SAFETY: the types are those of the documentation, and the pointers are valid during
    // the calls. The reader comes with a reference for us.
    unsafe {
        let startup: Startup = function(w!("mfplat.dll"), s!("MFStartup"))?;
        let open: Open = function(w!("mfreadwrite.dll"), s!("MFCreateSourceReaderFromURL"))?;
        // It is never shut down, as it costs nothing while it is idle.
        startup(MF_VERSION, MFSTARTUP_LITE).ok()?;
        open(PCWSTR(path.as_ptr()), std::ptr::null_mut(), &mut reader).ok()?;
        Ok(IMFSourceReader::from_raw(reader))
    }
}

fn decode(path: &Path, seconds: f32) -> Result<Vec<f32>> {
    const STREAM: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let _com = Com::init()?;
    let reader = open(path)?;
    // SAFETY: plain COM calls with valid pointers. The buffer is only read while it is
    // locked, and holds floats as asked for.
    unsafe {
        let wanted = reader.GetNativeMediaType(STREAM, 0)?;
        wanted.DeleteAllItems()?;
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        reader.SetCurrentMediaType(STREAM, None, &wanted)?;
        let format = reader.GetCurrentMediaType(STREAM)?;
        let channels = format.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?.max(1) as usize;
        let rate = format.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?.max(1);
        let enough = (seconds * rate as f32) as usize;
        let mut mono: Vec<f32> = Vec::new();
        while mono.len() < enough {
            let (mut flags, mut sample) = (0, None);
            reader.ReadSample(STREAM, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut data, mut length) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut data, None, Some(&mut length))?;
                let bytes = slice::from_raw_parts(data, length as usize);
                let floats = bytes.chunks_exact(4);
                let floats: Vec<f32> = floats
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    .collect();
                buffer.Unlock()?;
                let frames = floats.chunks_exact(channels);
                mono.extend(frames.map(|frame| frame.iter().sum::<f32>() / channels as f32));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        mono.truncate(enough);
        Ok(at_our_rate(&mono, rate))
    }
}

fn at_our_rate(mono: &[f32], rate: u32) -> Vec<f32> {
    if rate == RATE {
        return mono.to_vec();
    }
    let speed = f64::from(rate) / f64::from(RATE);
    let mut resampler = Resampler::for_speed(speed);
    let stereo: Vec<f32> = mono.iter().flat_map(|x| [*x; 2]).collect();
    resampler.push(&stereo);
    let mut out = vec![0.0; (mono.len() as f64 / speed) as usize * 2];
    let frames = resampler.pull(&mut out, speed);
    out[..frames * 2].chunks_exact(2).map(|f| f[0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stereo file with 16 bits.
    fn wav(rate: u32, seconds: f32) -> Vec<u8> {
        let frames = (seconds * rate as f32) as u32;
        let size = frames * 4;
        let mut file = Vec::new();
        file.extend(b"RIFF");
        file.extend((36 + size).to_le_bytes());
        file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        file.extend(rate.to_le_bytes());
        file.extend((rate * 4).to_le_bytes());
        file.extend(b"\x04\0\x10\0data");
        file.extend(size.to_le_bytes());
        for i in 0..frames {
            let t = i as f32 / rate as f32;
            let x = (0.5 * (std::f32::consts::TAU * 1000.0 * t).sin() * 32_767.0) as i16;
            file.extend(x.to_le_bytes());
            file.extend(x.to_le_bytes());
        }
        file
    }

    #[test]
    fn files_become_mono_at_our_rate() {
        let path = std::env::temp_dir().join(format!("eq-file-{}.wav", std::process::id()));
        for rate in [44_100, 48_000, 96_000] {
            std::fs::write(&path, wav(rate, 1.0)).unwrap();
            let audio = read(&path, 0.5).unwrap();
            let length = audio.len() as f32 / RATE as f32;
            assert!((length - 0.5).abs() < 0.01, "{rate}: {length}");
            let middle = &audio[audio.len() / 4..audio.len() / 4 * 3];
            let power = middle.iter().map(|x| x * x).sum::<f32>() / middle.len() as f32;
            assert!((power.sqrt() - 0.354).abs() < 0.01, "{rate}: {power}");
            let turns = middle.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0));
            let turns = turns.count() as f32 / middle.len() as f32 * RATE as f32;
            assert!((turns - 2000.0).abs() < 20.0, "{rate}: {turns}");
        }
        std::fs::write(&path, b"no sound").unwrap();
        assert!(read(&path, 0.5).is_err());
        let _ = std::fs::remove_file(&path);
    }
}
