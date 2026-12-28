//! Finds the graphics card that runs the main display.

/// The file name of the Vulkan driver of the graphics card that runs the main display, e.g.
/// `igvk64.json`. `None` if it has none, and always on other systems than Windows.
///
/// Only looks into the registry: asking the drivers themselves would wake up a second graphics
/// card that sleeps to save power, which takes about two seconds.
#[cfg(target_os = "windows")]
pub fn display_vulkan_driver() -> Option<String> {
    use std::path::Path;
    use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;

    let key = main_display_key()?;
    // `\Registry\Machine\System\…`, as the kernel calls it
    let subkey = key
        .get(..MACHINE.len())
        .filter(|start| start.eq_ignore_ascii_case(MACHINE))
        .and_then(|_| key.get(MACHINE.len()..))?;
    let driver = crate::registry::read_text(HKEY_LOCAL_MACHINE, subkey, "VulkanDriverName")?;
    let driver = Path::new(&driver);
    let name = driver.file_name()?.to_str()?;
    driver.is_file().then(|| name.to_string())
}

#[cfg(target_os = "windows")]
const MACHINE: &str = r"\Registry\Machine\";

/// Where the registry describes the graphics card of the main display.
#[cfg(target_os = "windows")]
fn main_display_key() -> Option<String> {
    use windows_sys::Win32::Graphics::Gdi::{
        DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW, EnumDisplayDevicesW,
    };

    (0..).find_map(|index| {
        // SAFETY: All zeros are a valid value for this struct of numbers.
        let mut device: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        device.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        // SAFETY: `device` is valid and says how large it is.
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), index, &mut device, 0) } == 0 {
            // No more devices
            return Some(None);
        }
        if device.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE == 0 {
            return None;
        }
        let key = device.DeviceKey;
        let end = key.iter().position(|&unit| unit == 0).unwrap_or(key.len());
        Some(Some(String::from_utf16_lossy(&key[..end])))
    })?
}

/// The other systems start fast enough without it.
#[cfg(not(target_os = "windows"))]
pub fn display_vulkan_driver() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::display_vulkan_driver;

    /// Not every computer has a Vulkan driver, for example those that run the tests on GitHub.
    #[test]
    fn a_driver_is_the_name_of_a_file() {
        if let Some(driver) = display_vulkan_driver() {
            assert!(driver.ends_with(".json"), "{driver}");
            assert!(!driver.contains(['\\', '/']), "{driver}");
        }
    }
}
