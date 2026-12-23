//! The first Xbox pad, or a PlayStation pad if there is none.

use super::log::log;
use crate::input::Pad;
use crate::input::names::Family;
use crate::input::ps_pad::Model;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::HumanInterfaceDevice::{HIDD_ATTRIBUTES, HidD_GetAttributes, HidD_GetHidGuid};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
use windows_sys::core::GUID;

/// XInput searches for new hardware each time an empty slot is read, which takes long.
const LOOK_AGAIN: Duration = Duration::from_millis(500);
static NO_XBOX_PAD: Mutex<Option<Instant>> = Mutex::new(None);

/// The last report of a PlayStation pad. These come all the time, so an old one means the pad is gone.
static PLAYSTATION: Mutex<Option<(Pad, Instant)>> = Mutex::new(None);
const STALE: Duration = Duration::from_secs(1);

pub fn read() -> Option<(Pad, Family)> {
    if let Some(pad) = xbox() {
        return Some((pad, Family::Xbox));
    }
    let (pad, at) = (*PLAYSTATION.lock().unwrap())?;
    (at.elapsed() < STALE).then_some((pad, Family::PlayStation))
}

fn xbox() -> Option<Pad> {
    let mut missing = NO_XBOX_PAD.lock().unwrap();
    if missing.is_some_and(|since| since.elapsed() < LOOK_AGAIN) {
        return None;
    }
    let mut state = XINPUT_STATE::default();
    let found = unsafe { XInputGetState(0, &mut state) } == 0;
    *missing = (!found).then(Instant::now);
    let pad = state.Gamepad;
    found.then(|| {
        Pad::from_xbox(
            pad.wButtons,
            [pad.bLeftTrigger, pad.bRightTrigger],
            [pad.sThumbLX, pad.sThumbLY],
            [pad.sThumbRX, pad.sThumbRY],
        )
    })
}

/// Reads PlayStation pads for as long as the game runs.
pub fn watch_playstation() {
    loop {
        if let Some((device, model)) = unsafe { find_playstation() } {
            let mut report = [0; 1024];
            let mut size = 0;
            while unsafe { ReadFile(device, report.as_mut_ptr(), report.len() as u32, &mut size, null_mut()) } != 0 {
                if let Some(pad) = model.parse(&report[..size as usize]) {
                    *PLAYSTATION.lock().unwrap() = Some((pad, Instant::now()));
                }
            }
            log!("the {model:?} is gone: {}", std::io::Error::last_os_error());
            unsafe { CloseHandle(device) };
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

unsafe fn find_playstation() -> Option<(HANDLE, Model)> {
    let mut class = GUID::from_u128(0);
    HidD_GetHidGuid(&mut class);
    let devices = SetupDiGetClassDevsW(&class, null_mut(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
    if devices == INVALID_HANDLE_VALUE as isize {
        return None;
    }
    let interface = |index| {
        let size = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
        let mut interface = SP_DEVICE_INTERFACE_DATA { cbSize: size, ..Default::default() };
        let found = SetupDiEnumDeviceInterfaces(devices, null_mut(), &class, index, &mut interface) != 0;
        found.then_some(interface)
    };
    let found = (0..).map_while(interface).find_map(|interface| open(devices, &interface));
    SetupDiDestroyDeviceInfoList(devices);
    found
}

unsafe fn open(devices: HDEVINFO, interface: &SP_DEVICE_INTERFACE_DATA) -> Option<(HANDLE, Model)> {
    /// The path of a device follows its size.
    #[repr(C, align(8))]
    struct Detail([u16; 512]);
    let mut detail = Detail([0; 512]);
    let header = detail.0.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
    (*header).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
    let size = size_of::<Detail>() as u32;
    if SetupDiGetDeviceInterfaceDetailW(devices, interface, header, size, null_mut(), null_mut()) == 0 {
        return None;
    }
    let path = (&raw const (*header).DevicePath).cast::<u16>();
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
    let device = CreateFileW(path, GENERIC_READ, share, null_mut(), OPEN_EXISTING, 0, null_mut());
    if device == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut ids = HIDD_ATTRIBUTES { Size: size_of::<HIDD_ATTRIBUTES>() as u32, ..Default::default() };
    let known = HidD_GetAttributes(device, &mut ids);
    let model = Model::from_ids(ids.VendorID, ids.ProductID).filter(|_| known);
    match model {
        Some(model) => log!("found a {model:?}, {:04x}:{:04x}", ids.VendorID, ids.ProductID),
        None => _ = CloseHandle(device),
    }
    model.map(|model| (device, model))
}

/// Leaves `pad` as if a PlayStation pad had just reported it.
#[cfg(test)]
pub fn pretend(pad: Pad) {
    *PLAYSTATION.lock().unwrap() = Some((pad, Instant::now()));
}
