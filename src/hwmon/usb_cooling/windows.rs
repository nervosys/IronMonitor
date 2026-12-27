use super::{controller, Controller, Model};
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};

use windows::core::{HRESULT, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW,
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_BUFFER_SMALL, CR_SUCCESS,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid, HidD_GetPreparsedData,
    HidP_GetCaps, HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{ERROR_IO_PENDING, HANDLE};
use windows::Win32::Storage::FileSystem::{ReadFile, FILE_FLAG_OVERLAPPED};
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::System::IO::{
    CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
};

pub(super) fn read_controllers() -> Result<Vec<Controller>, String> {
    let paths = hid_paths()?;
    let mut controllers = Vec::new();
    for path in paths {
        // Query identifiers with no data access. Only open a data handle on a
        // collection that reports one of the supported VID/PID pairs.
        let Some(model) = OpenOptions::new()
            .access_mode(0)
            .open(&path)
            .ok()
            .and_then(|file| model(&file))
        else {
            continue;
        };
        let report = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OVERLAPPED.0)
            .open(&path)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::PermissionDenied => {
                    "access to the controller's Windows HID collection was denied"
                }
                _ => "the controller's Windows HID collection could not be opened",
            })
            .and_then(|file| read_status(&file, model));
        controllers.push(controller(
            path.to_string_lossy().to_lowercase(),
            model,
            report,
        ));
    }
    Ok(controllers)
}

fn hid_paths() -> Result<Vec<OsString>, String> {
    // SAFETY: the HID class GUID is returned by value. CfgMgr32 writes to the
    // sized UTF-16 buffer and reports a stale size if the device list grows.
    unsafe {
        let guid = HidD_GetHidGuid();
        for _ in 0..3 {
            let mut length = 0;
            let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
            let status =
                CM_Get_Device_Interface_List_SizeW(&mut length, &guid, PCWSTR::null(), flags);
            if status != CR_SUCCESS {
                return Err(format!(
                    "Windows HID enumeration could not get the interface list size (status {})",
                    status.0
                ));
            }
            let mut buffer = vec![0; length as usize];
            let status = CM_Get_Device_Interface_ListW(&guid, PCWSTR::null(), &mut buffer, flags);
            if status == CR_BUFFER_SMALL {
                continue;
            }
            if status != CR_SUCCESS {
                return Err(format!(
                    "Windows HID enumeration could not read the interface list (status {})",
                    status.0
                ));
            }
            return Ok(buffer
                .split(|&unit| unit == 0)
                .take_while(|entry| !entry.is_empty())
                .map(OsString::from_wide)
                .collect());
        }
    }
    Err("the Windows HID interface list changed during enumeration".into())
}

fn model(file: &File) -> Option<Model> {
    let mut attributes = HIDD_ATTRIBUTES {
        Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
        ..Default::default()
    };
    // SAFETY: the file handle is live and the attribute buffer matches its size field.
    let read = unsafe { HidD_GetAttributes(HANDLE(file.as_raw_handle()), &mut attributes) };
    if read.as_bool() {
        Model::from_usb_id(attributes.VendorID, attributes.ProductID)
    } else {
        None
    }
}

fn report_length(handle: HANDLE) -> Result<usize, &'static str> {
    let mut data = PHIDP_PREPARSED_DATA::default();
    let mut caps = HIDP_CAPS::default();
    // SAFETY: Windows allocates preparsed data on success. Only HidP_GetCaps
    // uses this allocation, and it is freed before returning.
    unsafe {
        if !HidD_GetPreparsedData(handle, &mut data).as_bool() {
            return Err("the controller's Windows HID report descriptor could not be opened");
        }
        let status = HidP_GetCaps(data, &mut caps);
        let _ = HidD_FreePreparsedData(data);
        if status != HIDP_STATUS_SUCCESS || !(1..=4096).contains(&caps.InputReportByteLength) {
            return Err("the controller has no supported Windows HID input report");
        }
    }
    Ok(usize::from(caps.InputReportByteLength))
}

fn read_status(file: &File, model: Model) -> Result<Vec<u8>, &'static str> {
    let handle = HANDLE(file.as_raw_handle());
    let mut buffer = vec![0; report_length(handle)?];
    // SAFETY: successful CreateEventW returns an owned handle. OwnedHandle
    // closes it after the last overlapped operation has completed.
    let event_handle = unsafe {
        let event = CreateEventW(None, true, false, PCWSTR::null())
            .map_err(|_| "a Windows HID read event could not be allocated")?;
        OwnedHandle::from_raw_handle(event.0)
    };
    let event = HANDLE(event_handle.as_raw_handle());
    let deadline = Instant::now() + Duration::from_millis(1800);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("the controller did not send a HID status report within the timeout");
        }
        let count = read_report(
            handle,
            event,
            &mut buffer,
            remaining.as_millis().max(1) as u32,
        )?;
        if count == 0 {
            return Err("the controller's Windows HID collection was disconnected");
        }
        if model.is_status_report(&buffer[..count]) {
            buffer.truncate(count);
            return Ok(buffer);
        }
    }
}

fn read_report(
    handle: HANDLE,
    event: HANDLE,
    buffer: &mut [u8],
    timeout: u32,
) -> Result<usize, &'static str> {
    let mut overlap = OVERLAPPED {
        hEvent: event,
        ..Default::default()
    };
    let mut count = 0;
    // SAFETY: the file was opened for overlapped I/O. The buffer, event and
    // OVERLAPPED outlive the request, including cancellation. There is one
    // outstanding request on this handle and event at a time.
    unsafe {
        if let Err(error) = ReadFile(handle, Some(buffer), None, Some(&mut overlap)) {
            if error.code() != HRESULT::from_win32(ERROR_IO_PENDING.0) {
                return Err("reading the controller's Windows HID collection failed");
            }
        }
        if GetOverlappedResultEx(handle, &overlap, &mut count, timeout, false).is_err() {
            let _ = CancelIoEx(handle, Some(&overlap));
            let _ = GetOverlappedResult(handle, &overlap, &mut count, true);
            return Err("the Windows HID read timed out or the controller stopped responding");
        }
    }
    usize::try_from(count)
        .ok()
        .filter(|&length| length <= buffer.len())
        .ok_or("Windows reported an invalid HID input length")
}
