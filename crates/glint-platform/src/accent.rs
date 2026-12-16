use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

/// The accent colour picked in Windows Settings, as sRGB. `None` when Windows has none stored.
#[must_use]
pub fn accent_color() -> Option<[u8; 3]> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: reads one DWORD into `value`, whose size is passed alongside.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\DWM"),
            w!("AccentColor"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&raw mut size),
        )
    };
    status.is_ok().then(|| from_abgr(value))
}

/// Windows stores the accent as 0xAABBGGRR.
fn from_abgr(value: u32) -> [u8; 3] {
    let [r, g, b, _] = value.to_le_bytes();
    [r, g, b]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_accent_unpacks_red_green_blue() {
        assert_eq!(from_abgr(0xFFD7_7800), [0x00, 0x78, 0xD7]);
        assert_eq!(from_abgr(0x0012_3456), [0x56, 0x34, 0x12]);
    }

    #[test]
    fn reads_the_signed_in_users_accent() {
        assert!(
            accent_color().is_some(),
            "Windows 11 always stores an accent"
        );
    }
}
