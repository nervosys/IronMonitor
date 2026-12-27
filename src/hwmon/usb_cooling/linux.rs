use super::{controller, Controller, Model};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) fn read_controllers() -> Result<Vec<Controller>, String> {
    let hidraw = match fs::read_dir("/sys/class/hidraw") {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("Linux hidraw enumeration failed: {error}")),
    };

    let mut controllers = Vec::new();
    for entry in hidraw {
        let entry =
            entry.map_err(|error| format!("a Linux HID interface could not be listed: {error}"))?;
        let device = entry.path().join("device");
        let model = fs::read_to_string(device.join("uevent"))
            .ok()
            .as_deref()
            .and_then(model_from_uevent);
        let Some(model) = model else { continue };
        if device.join("hwmon").is_dir() {
            // The kernel already exposes this interface through the hwmon walk.
            continue;
        }

        // The HID instance and hidraw numbers change after reconnect. Their
        // parent is the USB interface path and identifies the port.
        let location = device.canonicalize().ok();
        let key = location
            .as_deref()
            .and_then(Path::parent)
            .unwrap_or(&device)
            .to_string_lossy()
            .into_owned();
        let node = Path::new("/dev").join(entry.file_name());
        let report = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(node)
            .map_err(|error| match error.kind() {
                io::ErrorKind::PermissionDenied => {
                    "access to the controller's Linux hidraw device was denied"
                }
                _ => "the controller's Linux hidraw device could not be opened",
            })
            .and_then(|file| read_status(&file, model));
        controllers.push(controller(key, model, report));
    }
    Ok(controllers)
}

fn model_from_uevent(uevent: &str) -> Option<Model> {
    let id = uevent
        .lines()
        .find_map(|line| line.strip_prefix("HID_ID="))?;
    let mut parts = id.split(':');
    let bus = u16::from_str_radix(parts.next()?, 16).ok()?;
    if bus != 3 {
        return None;
    }
    let vendor = u16::from_str_radix(parts.next()?, 16).ok()?;
    let product = u16::from_str_radix(parts.next()?, 16).ok()?;
    Model::from_usb_id(vendor, product)
}

fn read_status(mut file: &File, model: Model) -> Result<Vec<u8>, &'static str> {
    let deadline = Instant::now() + Duration::from_millis(1800);
    let mut buffer = [0; 4096];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("the controller did not send a HID status report within the timeout");
        }
        let mut request = libc::pollfd {
            fd: file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: the file remains open and poll writes to exactly one pollfd.
        let ready = unsafe { libc::poll(&mut request, 1, remaining.as_millis().max(1) as i32) };
        if ready == 0 {
            continue;
        }
        if ready < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err("polling the controller's Linux hidraw device failed");
        }

        if request.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
            return Err("the controller's Linux hidraw device stopped responding");
        }
        match file.read(&mut buffer) {
            Ok(0) => return Err("the controller's Linux hidraw device was disconnected"),
            Ok(count) if model.is_status_report(&buffer[..count]) => {
                return Ok(buffer[..count].to_vec())
            }
            Ok(_) => (),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => return Err("reading the controller's Linux hidraw device failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_only_the_supported_usb_models() {
        assert_eq!(
            model_from_uevent("HID_ID=0003:00003904:0000F001\n"),
            Some(Model::Arctic)
        );
        assert_eq!(
            model_from_uevent("HID_ID=0003:00000C70:0000F00E\n"),
            Some(Model::D5Next)
        );
        assert_eq!(model_from_uevent("HID_ID=0005:00003904:0000F001\n"), None);
        assert_eq!(model_from_uevent("HID_ID=0003:00003904:0000F002\n"), None);
    }
}
