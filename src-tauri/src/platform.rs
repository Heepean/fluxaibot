//! Platform-specific helpers.

use std::path::PathBuf;

pub struct Platform;

impl Platform {
    pub fn os_version() -> String {
        #[cfg(windows)]
        {
            let mut ver = String::from("Windows 10/11 x64");
            // Read version from registry to avoid windows crate version conflicts.
            let hk = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE);
            if let Ok(subkey) = hk.open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") {
                if let Ok(product_name) = subkey.get_value::<String, _>("ProductName") {
                    if let Ok(build) = subkey.get_value::<u32, _>("CurrentBuildNumber") {
                        ver = format!("{} (build {})", product_name, build);
                    }
                }
            }
            ver
        }
        #[cfg(target_os = "linux")]
        {
            let pretty = std::fs::read_to_string("/etc/os-release")
                .ok()
                .and_then(|contents| {
                    contents.lines().find_map(|line| {
                        line.strip_prefix("PRETTY_NAME=")
                            .map(|value| value.trim().trim_matches('"').to_string())
                    })
                })
                .filter(|name| !name.is_empty());
            let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease")
                .map(|value| value.trim().to_string())
                .unwrap_or_default();
            match (pretty, kernel.is_empty()) {
                (Some(name), false) => format!("{name} (kernel {kernel})"),
                (Some(name), true) => name,
                (None, false) => format!("Linux (kernel {kernel})"),
                (None, true) => "Linux".to_string(),
            }
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            std::env::consts::OS.to_string()
        }
    }

    pub fn app_data_dir() -> Result<PathBuf, String> {
        #[cfg(windows)]
        {
            let local_app_data = std::env::var_os("LOCALAPPDATA")
                .ok_or_else(|| "Windows LOCALAPPDATA is not available".to_string())?;
            Ok(PathBuf::from(local_app_data).join("FluxAiBot"))
        }
        #[cfg(target_os = "linux")]
        {
            if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
                return Ok(PathBuf::from(xdg).join("FluxAiBot"));
            }
            let home = std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    "Cannot locate the Linux app data folder: HOME and XDG_DATA_HOME are unset"
                        .to_string()
                })?;
            Ok(PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("FluxAiBot"))
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            Err("FluxAiBot does not support this operating system".to_string())
        }
    }

    pub fn home_dir() -> Option<PathBuf> {
        #[cfg(windows)]
        {
            std::env::var_os("USERPROFILE")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        }
        #[cfg(not(windows))]
        {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        }
    }

    pub fn find_executable(name: &str) -> Option<PathBuf> {
        which::which(name).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_os_version_is_descriptive() {
        assert!(!Platform::os_version().trim().is_empty());
    }

    #[test]
    fn test_app_data_dir() {
        let dir = Platform::app_data_dir();
        assert_eq!(
            dir.unwrap().file_name().and_then(|name| name.to_str()),
            Some("FluxAiBot")
        );
    }
}
