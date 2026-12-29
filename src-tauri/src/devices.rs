//! What Windows knows about an output device and libmpv does not say: how it
//! is connected, and whether it has a volume of its own.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Bus {
    /// A DAC, but also the dongle of a wireless headset: they look the same.
    Usb,
    Bluetooth,
    Other,
    Unknown,
}

impl Bus {
    fn from_enumerator(name: Option<&str>) -> Self {
        match name.map(str::to_ascii_uppercase).as_deref() {
            None | Some("") => Self::Unknown,
            Some("USB") => Self::Usb,
            // BTHENUM, BTHHFENUM, BTHLEDEVICE, BTHLEENUM
            Some(name) if name.starts_with("BTH") => Self::Bluetooth,
            Some(_) => Self::Other,
        }
    }
}

/// The Windows volume of a device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    pub percent: i64,
    pub db: f64,
    pub min_db: f64,
    /// Done by the device. Otherwise Windows does it, and exclusive output
    /// goes past it.
    pub hardware: bool,
    /// Iwaks in the Windows volume mixer. Exclusive output goes past it.
    pub mixer_db: f64,
    /// The device or Iwaks is muted in Windows.
    pub muted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Facts {
    pub bus: Bus,
    pub level: Level,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Volume {
    Db(f64),
    Percent(i64),
}

/// libmpv leaves out the part every output device has in common.
fn endpoint_id(mpv_name: &str) -> Option<String> {
    let guid = mpv_name.strip_prefix("wasapi/")?;
    (guid.starts_with('{') && guid.ends_with('}')).then(|| format!("{{0.0.0.00000000}}.{guid}"))
}

/// Fails when the device is not there.
pub fn facts(mpv_name: &str) -> Result<Facts, String> {
    windows::with_device(mpv_name, windows::read)
}

/// Set the volume the device does itself.
pub fn set_volume(mpv_name: &str, volume: Volume) -> Result<(), String> {
    windows::with_device(mpv_name, move |device| windows::write(device, volume))
}

#[cfg(windows)]
mod windows {
    use ::windows::Win32::Devices::FunctionDiscovery::PKEY_Device_EnumeratorName;
    use ::windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use ::windows::Win32::Media::Audio::{
        IAudioSessionManager, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
        DEVICE_STATE_ACTIVE,
    };
    use ::windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
        STGM_READ,
    };

    use super::{endpoint_id, Bus, Facts, Level, Volume};

    /// `ENDPOINT_HARDWARE_SUPPORT_VOLUME`
    const HARDWARE_VOLUME: u32 = 1;

    /// Runs on its own thread, because COM is set up per thread and the ones of
    /// Tauri are set up differently.
    pub fn with_device<T: Send + 'static>(
        mpv_name: &str,
        run: impl FnOnce(&IMMDevice) -> ::windows::core::Result<T> + Send + 'static,
    ) -> Result<T, String> {
        let id = endpoint_id(mpv_name).ok_or("not a single output device")?;
        std::thread::spawn(move || {
            // SAFETY: every COM object lives inside `find_and_run`, so all are
            // released before COM is shut down on this thread.
            unsafe {
                CoInitializeEx(None, COINIT_MULTITHREADED)
                    .ok()
                    .map_err(|e| e.to_string())?;
                let done = find_and_run(&id, run);
                CoUninitialize();
                done
            }
        })
        .join()
        .unwrap_or_else(|_| Err("reading the device failed".into()))
    }

    unsafe fn find_and_run<T>(
        id: &str,
        run: impl FnOnce(&IMMDevice) -> ::windows::core::Result<T>,
    ) -> Result<T, String> {
        let find = || -> ::windows::core::Result<IMMDevice> {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            all.GetDevice(&::windows::core::HSTRING::from(id))
        };
        let device = find().map_err(|e| e.to_string())?;
        if device.GetState().map_err(|e| e.to_string())? != DEVICE_STATE_ACTIVE {
            return Err("the device is not connected".into());
        }
        run(&device).map_err(|e| e.to_string())
    }

    pub fn read(device: &IMMDevice) -> ::windows::core::Result<Facts> {
        // SAFETY: the device is alive and every out pointer is a local.
        unsafe {
            let bus = device
                .OpenPropertyStore(STGM_READ)
                .and_then(|store| store.GetValue(&PKEY_Device_EnumeratorName))
                .map(|value| value.to_string())
                .ok();
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let (mut min, mut max, mut step) = (0.0, 0.0, 0.0);
            volume.GetVolumeRange(&mut min, &mut max, &mut step)?;
            // The one libmpv plays through: the default session of Iwaks.
            let sessions: IAudioSessionManager = device.Activate(CLSCTX_ALL, None)?;
            let mixer = sessions.GetSimpleAudioVolume(None, 0)?;
            Ok(Facts {
                bus: Bus::from_enumerator(bus.as_deref()),
                level: Level {
                    percent: (f64::from(volume.GetMasterVolumeLevelScalar()?) * 100.0).round()
                        as i64,
                    db: volume.GetMasterVolumeLevel()?.into(),
                    min_db: min.into(),
                    hardware: volume.QueryHardwareSupport()? & HARDWARE_VOLUME != 0,
                    mixer_db: 20.0 * f64::from(mixer.GetMasterVolume()?).log10(),
                    muted: volume.GetMute()?.as_bool() || mixer.GetMute()?.as_bool(),
                },
            })
        }
    }

    pub fn write(device: &IMMDevice, to: Volume) -> ::windows::core::Result<()> {
        // SAFETY: as above; no event context is passed.
        unsafe {
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            match to {
                Volume::Db(db) => {
                    let (mut min, mut max, mut step) = (0.0, 0.0, 0.0);
                    volume.GetVolumeRange(&mut min, &mut max, &mut step)?;
                    volume.SetMasterVolumeLevel((db as f32).clamp(min, max), std::ptr::null())
                }
                Volume::Percent(percent) => volume.SetMasterVolumeLevelScalar(
                    percent.clamp(0, 100) as f32 / 100.0,
                    std::ptr::null(),
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bus_comes_from_the_enumerator() {
        for (name, bus) in [
            (Some("USB"), Bus::Usb),
            (Some("BTHENUM"), Bus::Bluetooth),
            (Some("BTHHFENUM"), Bus::Bluetooth),
            (Some("BthLEDevice"), Bus::Bluetooth),
            (Some("HDAUDIO"), Bus::Other),
            (Some(""), Bus::Unknown),
            (None, Bus::Unknown),
        ] {
            assert_eq!(Bus::from_enumerator(name), bus, "{name:?}");
        }
    }

    #[test]
    fn only_a_device_chosen_by_name_has_an_id() {
        assert_eq!(
            endpoint_id("wasapi/{ab-1}").as_deref(),
            Some("{0.0.0.00000000}.{ab-1}")
        );
        for name in ["", "auto", "wasapi", "wasapi/", "null/test"] {
            assert_eq!(endpoint_id(name), None, "{name}");
        }
        assert!(facts("").is_err());
    }

    #[test]
    fn a_device_that_is_gone_is_an_error() {
        assert!(facts("wasapi/{00000000-0000-0000-0000-000000000000}").is_err());
    }
}
