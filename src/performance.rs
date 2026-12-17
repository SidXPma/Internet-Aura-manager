use crate::model::Settings;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    fs::File,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::Path,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};
use windows_sys::Win32::{
    NetworkManagement::IpHelper::{GetBestInterface, GetIfEntry2, IF_TYPE_IEEE80211, MIB_IF_ROW2},
    Networking::WinSock::{
        NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityCostHintFixed,
        NetworkConnectivityCostHintUnrestricted, NetworkConnectivityCostHintVariable,
    },
    Storage::FileSystem::{
        FILE_ALLOCATION_INFO, FileAllocationInfo, GetDiskFreeSpaceExW, SetFileInformationByHandle,
    },
    System::{
        LibraryLoader::{GetModuleHandleW, GetProcAddress},
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
    },
};

type ConnectivityHint = unsafe extern "system" fn(*mut NL_NETWORK_CONNECTIVITY_HINT) -> u32;

fn connectivity_hint() -> Option<NL_NETWORK_CONNECTIVITY_HINT> {
    static API: OnceLock<Option<ConnectivityHint>> = OnceLock::new();
    let read = (*API.get_or_init(|| {
        // IP Helper is already loaded for the route functions. The cost hint
        // export was added in Windows 10 version 2004.
        unsafe {
            let module = GetModuleHandleW(windows_sys::core::w!("iphlpapi.dll"));
            if module.is_null() {
                return None;
            }
            GetProcAddress(module, windows_sys::core::s!("GetNetworkConnectivityHint")).map(
                |address| {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, ConnectivityHint>(
                        address,
                    )
                },
            )
        }
    }))?;
    let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
    // SAFETY: read is the Windows export with its documented ABI.
    (unsafe { read(&mut hint) } == 0).then_some(hint)
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    wifi: bool,
    metered: bool,
    unmetered: bool,
    saver: bool,
}
impl Environment {
    pub fn unmetered(self) -> bool {
        self.unmetered
    }
    pub fn detect() -> Self {
        // These calls read local routing, connectivity cost and power status.
        // GetBestInterface resolves a route without sending a network request.
        unsafe {
            let mut index = 0;
            let mut row = MIB_IF_ROW2::default();
            let mut power = SYSTEM_POWER_STATUS::default();
            let wifi = if GetBestInterface(u32::from_ne_bytes([1, 1, 1, 1]), &mut index) == 0 {
                row.InterfaceIndex = index;
                GetIfEntry2(&mut row) == 0 && row.Type == IF_TYPE_IEEE80211
            } else {
                false
            };
            let hint = connectivity_hint();
            let metered = hint.is_some_and(|hint| {
                hint.Roaming
                    || hint.OverDataLimit
                    || hint.ConnectivityCost == NetworkConnectivityCostHintFixed
                    || hint.ConnectivityCost == NetworkConnectivityCostHintVariable
            });
            let saver = GetSystemPowerStatus(&mut power) != 0 && power.SystemStatusFlag == 1;
            Self {
                wifi,
                metered,
                unmetered: !metered
                    && hint.is_some_and(|hint| {
                        hint.ConnectivityCost == NetworkConnectivityCostHintUnrestricted
                    }),
                saver,
            }
        }
    }

    pub fn limits(self, settings: &Settings) -> (usize, usize) {
        if (settings.respect_metered && self.metered) || (settings.battery_saver && self.saver) {
            (1, 2)
        } else if settings.low_memory {
            (settings.parallel.min(2), 4)
        } else if settings.network_aware && self.wifi {
            (settings.parallel, 12)
        } else {
            (settings.parallel, 16)
        }
    }
}

pub struct Connections(AtomicUsize);
impl Default for Connections {
    fn default() -> Self {
        Self(AtomicUsize::new(16))
    }
}
impl Connections {
    pub fn update(&self, total: usize, jobs: usize) {
        self.0
            .store((total / jobs.max(1)).max(1), Ordering::Relaxed);
    }
    pub fn per_job(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }
}

pub fn check_space(folder: &Path, bytes: u64) -> Result<()> {
    let path: Vec<_> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // Windows may be unable to report the available quota for a remote disk.
    let known = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } != 0;
    ensure!(
        !known || bytes <= free,
        "The destination has insufficient disk space for this file."
    );
    Ok(())
}

pub fn reserve(file: &File, len: u64) -> Result<()> {
    let info = FILE_ALLOCATION_INFO {
        AllocationSize: i64::try_from(len).context("File exceeds the Windows allocation limit")?,
    };
    // SAFETY: File owns the live handle and info has the exact structure required
    // by FileAllocationInfo. Allocation and logical length are separate.
    let reserved = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileAllocationInfo,
            (&info as *const FILE_ALLOCATION_INFO).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    };
    if reserved == 0 {
        let error = std::io::Error::last_os_error();
        // Some removable filesystems and network shares only support set_len.
        if !matches!(error.raw_os_error(), Some(1 | 50 | 87 | 120)) {
            return Err(error).context("Could not reserve space for the file");
        }
    }
    file.set_len(len).context("Could not size the partial file")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compatibility_of_resource_policies() {
        let mut settings = Settings::default();
        assert_eq!(
            Environment {
                wifi: true,
                ..Default::default()
            }
            .limits(&settings),
            (3, 12)
        );
        assert_eq!(
            Environment {
                metered: true,
                ..Default::default()
            }
            .limits(&settings),
            (1, 2)
        );
        assert_eq!(
            Environment {
                saver: true,
                ..Default::default()
            }
            .limits(&settings),
            (1, 2)
        );
        settings.low_memory = true;
        assert_eq!(Environment::default().limits(&settings), (2, 4));
        let policy = Connections::default();
        policy.update(16, 3);
        assert_eq!(policy.per_job(), 5);
        policy.update(16, 1);
        assert_eq!(policy.per_job(), 16);
    }
}
