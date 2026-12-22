//! The Card: which of the PC's drives is the user's M8 Card. The user picks it
//! once; it is remembered by volume identity, so it is found again under
//! whatever drive letter it gets next time.

use crate::{Core, Error, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A drive plugged into the PC, as offered when choosing the Card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Drive {
    /// Where the drive is mounted now, e.g. `E:\`. It may differ next time.
    pub root: PathBuf,
    /// The volume identity (the serial number given when the drive was
    /// formatted), which stays the same whatever drive letter it gets.
    pub volume_id: String,
    /// The volume label, e.g. "M8"; may be empty.
    pub label: String,
    /// Whether Windows reports it as removable, as SD cards usually are.
    pub removable: bool,
    /// Bytes the app may still write to it.
    pub free_bytes: u64,
    /// The drive's whole size in bytes.
    pub total_bytes: u64,
    /// The allocation unit: every file takes a whole number of these.
    pub cluster_size: u64,
}

/// Lists the drives plugged into the PC. [`SystemDrives`] asks Windows; tests
/// hand [`Core::open_with_drives`] fake drives in temp folders.
pub trait Drives: Send {
    /// Every drive plugged in now, with its free space read fresh.
    fn list(&self) -> std::io::Result<Vec<Drive>>;
}

/// The user's chosen Card, as remembered in the Catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardChoice {
    /// The Card's volume identity, as in [`Drive::volume_id`].
    pub volume_id: String,
    /// Its volume label when it was chosen, to name it while it is unplugged.
    pub label: String,
}

impl Core {
    /// Every drive plugged into the PC, removable ones first, for choosing the Card.
    pub fn list_drives(&self) -> Result<Vec<Drive>> {
        let mut drives = self.drives.list()?;
        drives.sort_by_key(|d| !d.removable);
        Ok(drives)
    }

    /// Remember the drive with this volume identity as the user's M8 Card. It
    /// must be plugged in now.
    pub fn choose_card(&self, volume_id: &str) -> Result<()> {
        let drive = self
            .drives
            .list()?
            .into_iter()
            .find(|d| d.volume_id == volume_id)
            .ok_or_else(|| Error::UnknownDrive(volume_id.to_string()))?;
        self.catalog.set_card_choice(&CardChoice {
            volume_id: drive.volume_id,
            label: drive.label,
        })
    }

    /// The chosen Card where it is mounted now, or `None` if no Card is chosen
    /// or it is not plugged in.
    pub fn card(&self) -> Result<Option<Drive>> {
        let Some(choice) = self.catalog.card_choice()? else {
            return Ok(None);
        };
        Ok(self
            .drives
            .list()?
            .into_iter()
            .find(|d| d.volume_id == choice.volume_id))
    }

    /// The chosen Card, which must be plugged in.
    pub(crate) fn plugged_in_card(&self) -> Result<Drive> {
        let choice = self.catalog.card_choice()?.ok_or(Error::NoCardChosen)?;
        self.card()?.ok_or(Error::CardNotPlugged(choice.label))
    }
}

/// The PC's real drives, asked of Windows. Network drives and optical drives
/// are left out: neither can be an M8 Card.
pub struct SystemDrives;

#[cfg(windows)]
impl Drives for SystemDrives {
    fn list(&self) -> std::io::Result<Vec<Drive>> {
        use windows_sys::Win32::Storage::FileSystem::{
            GetDiskFreeSpaceExW, GetDiskFreeSpaceW, GetDriveTypeW, GetLogicalDriveStringsW,
            GetVolumeInformationW,
        };
        const DRIVE_REMOVABLE: u32 = 2;
        const DRIVE_FIXED: u32 = 3;

        let mut buffer = [0u16; 512];
        // SAFETY: the buffer's length is passed with it.
        let len = unsafe { GetLogicalDriveStringsW(buffer.len() as u32, buffer.as_mut_ptr()) };
        if len == 0 || len as usize > buffer.len() {
            return Err(std::io::Error::last_os_error());
        }
        let mut drives = Vec::new();
        for root in buffer[..len as usize].split(|&c| c == 0) {
            if root.is_empty() {
                continue;
            }
            let wide: Vec<u16> = root.iter().copied().chain([0]).collect();
            // SAFETY: `wide` is a NUL-terminated root path such as `E:\`.
            let kind = unsafe { GetDriveTypeW(wide.as_ptr()) };
            if kind != DRIVE_REMOVABLE && kind != DRIVE_FIXED {
                continue;
            }
            let mut label = [0u16; 261];
            let mut serial = 0u32;
            // SAFETY: each buffer's length is passed with it; unused outputs are null.
            let ok = unsafe {
                GetVolumeInformationW(
                    wide.as_ptr(),
                    label.as_mut_ptr(),
                    label.len() as u32,
                    &mut serial,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                )
            };
            if ok == 0 {
                continue; // e.g. a card reader with no card in it
            }
            let (mut free, mut total) = (0u64, 0u64);
            let (mut sectors_per_cluster, mut bytes_per_sector) = (0u32, 0u32);
            let (mut free_clusters, mut clusters) = (0u32, 0u32);
            // SAFETY: plain out-parameters; the unused one is null.
            let ok = unsafe {
                GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) != 0
                    && GetDiskFreeSpaceW(
                        wide.as_ptr(),
                        &mut sectors_per_cluster,
                        &mut bytes_per_sector,
                        &mut free_clusters,
                        &mut clusters,
                    ) != 0
            };
            if !ok {
                continue;
            }
            let label_len = label.iter().position(|&c| c == 0).unwrap_or(label.len());
            let root = String::from_utf16_lossy(root);
            drives.push(Drive {
                root: PathBuf::from(&root),
                volume_id: format!("{:04X}-{:04X}", serial >> 16, serial & 0xFFFF),
                label: String::from_utf16_lossy(&label[..label_len]),
                removable: kind == DRIVE_REMOVABLE,
                free_bytes: free,
                total_bytes: total,
                cluster_size: (sectors_per_cluster as u64 * bytes_per_sector as u64).max(1),
            });
        }
        Ok(drives)
    }
}

#[cfg(not(windows))]
impl Drives for SystemDrives {
    fn list(&self) -> std::io::Result<Vec<Drive>> {
        Ok(Vec::new())
    }
}
