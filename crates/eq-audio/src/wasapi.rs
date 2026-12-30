//! Thin safe wrappers around the parts of WASAPI the engine needs.

use std::io;
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::slice;
use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, ERROR_TIMEOUT, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, DEVICE_STATE_ACTIVE,
    EDataFlow, IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
    IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    WAVEFORMATEX, eCapture, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HRESULT, HSTRING, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, w};

use crate::Device;

/// `HRESULT_FROM_WIN32(ERROR_NOT_FOUND)`
const E_NOTFOUND: HRESULT = HRESULT(0x8007_0490_u32 as i32);
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const FRAME_BYTES: u16 = 8;
/// In units of 100 ns.
const RECORD_BUFFER: i64 = 2_000_000;

pub fn shell_open(target: &str) -> io::Result<()> {
    let target = HSTRING::from(target);
    // SAFETY: all pointers are valid for the duration of the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &target,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // Documented quirk: values above 32 mean success.
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// COM initialisation of the current thread.
pub struct Com(PhantomData<*const ()>);

impl Com {
    pub fn init() -> Result<Self> {
        // SAFETY: balanced by `CoUninitialize` on the same thread, as `Com` is
        // neither `Send` nor `Sync`.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self(PhantomData))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: see `init`.
        unsafe { CoUninitialize() };
    }
}

/// Raises the current thread to the "Pro Audio" scheduling class.
pub struct ProAudio(HANDLE);

impl ProAudio {
    pub fn enter() -> Option<Self> {
        let mut task = 0;
        // SAFETY: `task` outlives the call.
        unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) }
            .ok()
            .map(Self)
    }
}

impl Drop for ProAudio {
    fn drop(&mut self) {
        // SAFETY: the handle came from `AvSetMmThreadCharacteristicsW`.
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.0) };
    }
}

pub struct Enumerator<'a> {
    inner: IMMDeviceEnumerator,
    _com: PhantomData<&'a Com>,
}

impl<'a> Enumerator<'a> {
    pub fn new(_com: &'a Com) -> Result<Self> {
        // SAFETY: COM is initialised, as witnessed by `_com`.
        let inner = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        Ok(Self {
            inner,
            _com: PhantomData,
        })
    }

    pub fn outputs(&self) -> Result<Vec<Device>> {
        self.devices(eRender)
    }

    pub fn microphones(&self) -> Result<Vec<Device>> {
        self.devices(eCapture)
    }

    fn default(&self, flow: EDataFlow) -> Result<Option<String>> {
        // SAFETY: plain COM call.
        match unsafe { self.inner.GetDefaultAudioEndpoint(flow, eConsole) } {
            Ok(device) => device_id(&device).map(Some),
            Err(e) if e.code() == E_NOTFOUND => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn devices(&self, flow: EDataFlow) -> Result<Vec<Device>> {
        let default = self.default(flow)?;
        let mut devices = Vec::new();
        // SAFETY: indices stay below `GetCount`.
        unsafe {
            let list = self.inner.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
            for i in 0..list.GetCount()? {
                // A device may vanish at any time, skip it then.
                let Ok(device) = list.Item(i) else { continue };
                let (Ok(id), Ok(name)) = (device_id(&device), friendly_name(&device)) else {
                    continue;
                };
                let mut device = Device {
                    is_default: default.as_ref() == Some(&id),
                    has_apo: false,
                    id,
                    name,
                };
                device.has_apo = crate::apo::is_attached(&device, flow == eCapture);
                devices.push(device);
            }
        }
        Ok(devices)
    }

    pub fn device(&self, id: &str) -> Result<IMMDevice> {
        // SAFETY: the id is a valid string for the duration of the call.
        unsafe { self.inner.GetDevice(&HSTRING::from(id)) }
    }

    fn client(&self, id: &str) -> Result<IAudioClient> {
        // SAFETY: plain COM call.
        unsafe { self.device(id)?.Activate(CLSCTX_ALL, None) }
    }
}

fn device_id(device: &IMMDevice) -> Result<String> {
    // SAFETY: `GetId` allocates the string, we free it once.
    unsafe { take_string(device.GetId()?) }
}

fn friendly_name(device: &IMMDevice) -> Result<String> {
    // SAFETY: plain COM calls.
    let value = unsafe {
        device
            .OpenPropertyStore(STGM_READ)?
            .GetValue(&PKEY_Device_FriendlyName)?
    };
    Ok(value.to_string())
}

/// # Safety
/// `text` must be a valid string allocated with `CoTaskMemAlloc`.
unsafe fn take_string(text: PWSTR) -> Result<String> {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let result = text.to_string();
        CoTaskMemFree(Some(text.0 as _));
        Ok(result?)
    }
}

/// Stereo 32 bit float. Windows converts to and from the device format.
fn stereo(sample_rate: u32) -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
        nChannels: 2,
        nSamplesPerSec: sample_rate,
        nAvgBytesPerSec: sample_rate * FRAME_BYTES as u32,
        nBlockAlign: FRAME_BYTES,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

/// Tells that an audio client is ready.
#[windows_core::implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        // Nobody waits any more after a timeout.
        let _ = self.0.send(());
        Ok(())
    }
}

/// Client for what a program and those it has started are playing.
fn program_client(_com: &Com, id: u32) -> Result<IAudioClient> {
    let (send, activated) = mpsc::channel();
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: id,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    // Dropping it would free `params`, which it only borrows.
    let variant = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of_val(&params) as u32,
                        pBlobData: (&raw mut params).cast(),
                    },
                },
                ..Default::default()
            }),
        },
    });
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(send).into();
    // SAFETY: Windows copies the parameters before the call returns, and the
    // results are valid once the operation is complete.
    unsafe {
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*variant),
            &handler,
        )?;
        if activated.recv_timeout(Duration::from_secs(5)).is_err() {
            return Err(ERROR_TIMEOUT.into());
        }
        let mut result = HRESULT(0);
        let mut client: Option<IUnknown> = None;
        operation.GetActivateResult(&mut result, &mut client)?;
        result.ok()?;
        client.ok_or_else(windows::core::Error::empty)?.cast()
    }
}

/// Records from a microphone, from what is being played on an output or by a
/// program.
pub struct Recorder {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    sample_rate: u32,
}

impl Recorder {
    pub fn loopback(enumerator: &Enumerator, output: &str) -> Result<Self> {
        Self::open(enumerator, output, AUDCLNT_STREAMFLAGS_LOOPBACK, None)
    }

    pub fn microphone(enumerator: &Enumerator, id: &str, sample_rate: u32) -> Result<Self> {
        Self::open(enumerator, id, 0, Some(sample_rate))
    }

    /// Records what the program with this process id plays.
    pub fn program(com: &Com, id: u32, sample_rate: u32) -> Result<Self> {
        let client = program_client(com, id)?;
        Self::start(client, AUDCLNT_STREAMFLAGS_LOOPBACK, sample_rate)
    }

    /// Uses the rate of the device unless one is given.
    fn open(
        enumerator: &Enumerator,
        id: &str,
        flags: u32,
        sample_rate: Option<u32>,
    ) -> Result<Self> {
        let client = enumerator.client(id)?;
        let sample_rate = match sample_rate {
            Some(rate) => rate,
            // SAFETY: the format is freed after its last use.
            None => unsafe {
                let mix = client.GetMixFormat()?;
                let rate = (*mix).nSamplesPerSec;
                CoTaskMemFree(Some(mix as _));
                rate
            },
        };
        Self::start(client, flags, sample_rate)
    }

    fn start(client: IAudioClient, flags: u32, sample_rate: u32) -> Result<Self> {
        // SAFETY: the format lives until `Initialize` returns.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                RECORD_BUFFER,
                0,
                &stereo(sample_rate),
                None,
            )?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Self {
                client,
                capture,
                sample_rate,
            })
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Appends everything recorded so far as interleaved stereo. A loopback
    /// records nothing while no application plays audio.
    pub fn read(&self, out: &mut Vec<f32>) -> Result<()> {
        // SAFETY: between `GetBuffer` and `ReleaseBuffer`, `data` points to
        // `frames` stereo float frames, unless the silent flag is set.
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let samples = frames as usize * 2;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    out.resize(out.len() + samples, 0.0);
                } else {
                    out.extend_from_slice(slice::from_raw_parts(data.cast::<f32>(), samples));
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        // SAFETY: plain COM call.
        let _ = unsafe { self.client.Stop() };
    }
}

/// Event driven playback stream.
pub struct Playback {
    client: IAudioClient,
    render: IAudioRenderClient,
    event: Event,
    buffer_frames: u32,
}

impl Playback {
    pub fn open(enumerator: &Enumerator, id: &str, sample_rate: u32) -> Result<Self> {
        let client = enumerator.client(id)?;
        // SAFETY: the format lives until `Initialize` returns; the event is
        // owned by the result and closed after the client is released.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                0,
                0,
                &stereo(sample_rate),
                None,
            )?;
            let event = Event(CreateEventW(None, false, false, PCWSTR::null())?);
            client.SetEventHandle(event.0)?;
            let this = Self {
                render: client.GetService()?,
                buffer_frames: client.GetBufferSize()?,
                client,
                event,
            };
            // Start with a full buffer of silence.
            this.write(|samples| samples.fill(0.0))?;
            this.client.Start()?;
            Ok(this)
        }
    }

    /// Waits until the device wants more audio. Returns false on timeout.
    pub fn wait(&self, milliseconds: u32) -> bool {
        // SAFETY: the event is open as long as `self` exists.
        unsafe { WaitForSingleObject(self.event.0, milliseconds) == WAIT_OBJECT_0 }
    }

    /// Lets `fill` write all free frames as interleaved stereo.
    pub fn write(&self, fill: impl FnOnce(&mut [f32])) -> Result<()> {
        // SAFETY: `GetBuffer` returns room for `free` stereo float frames that
        // stay valid until `ReleaseBuffer`.
        unsafe {
            let free = self.buffer_frames - self.client.GetCurrentPadding()?;
            if free == 0 {
                return Ok(());
            }
            let data = self.render.GetBuffer(free)?;
            let samples = slice::from_raw_parts_mut(data.cast::<f32>(), free as usize * 2);
            samples.fill(0.0);
            fill(samples);
            self.render.ReleaseBuffer(free, 0)
        }
    }

    pub fn buffer_frames(&self) -> u32 {
        self.buffer_frames
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        // SAFETY: plain COM call.
        let _ = unsafe { self.client.Stop() };
    }
}

struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: we own the handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
