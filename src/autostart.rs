//! Start Jarvis when you sign in to Windows.
//! Uses the per-user "Run" key (HKCU\Software\Microsoft\Windows\CurrentVersion\Run),
//! which needs no admin rights and is what Task Manager › Startup apps shows.

#[allow(dead_code)]
const VALUE_NAME: &str = "Jarvis";

#[cfg(windows)]
mod imp {
    use super::VALUE_NAME;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    use winreg::RegKey;

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

    fn exe() -> Result<String, String> {
        let p = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok(format!("\"{}\"", p.display()))
    }

    pub fn is_enabled() -> bool {
        let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN, KEY_READ) else {
            return false;
        };
        match (key.get_value::<String, _>(VALUE_NAME), exe()) {
            (Ok(v), Ok(me)) => v.eq_ignore_ascii_case(&me),
            _ => false,
        }
    }

    pub fn set(enabled: bool) -> Result<(), String> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(RUN)
            .map_err(|e| e.to_string())?;
        if enabled {
            key.set_value(VALUE_NAME, &exe()?).map_err(|e| e.to_string())
        } else {
            let _ = key.delete_value(VALUE_NAME); // already gone is fine
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_enabled() -> bool {
        false
    }
    pub fn set(_enabled: bool) -> Result<(), String> {
        Err("Start with Windows is only available on Windows".into())
    }
}

pub use imp::{is_enabled, set};
