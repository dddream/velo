use crate::win::{from_wide_null, to_wide_null};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::NetworkManagement::WNet::{
    WNetAddConnection2W, WNetGetConnectionW, CONNECT_TEMPORARY, NETRESOURCEW, RESOURCETYPE_DISK,
};
use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;

#[derive(Default)]
pub(crate) struct Drives {
    pub mapped: Vec<(String, String)>,
    pub free: Vec<char>,
}

/// Some network providers wait for reconnection. Call only on a worker.
pub(crate) fn drives() -> Drives {
    let mut result = Drives::default();
    let mask = unsafe { GetLogicalDrives() };
    for letter in ('A'..='Z').rev() {
        let drive = format!("{letter}:");
        let mut buf = [0u16; 4096];
        let mut size = buf.len() as u32;
        let status = unsafe {
            WNetGetConnectionW(to_wide_null(&drive).as_ptr(), buf.as_mut_ptr(), &mut size)
        };
        if status == 0 || (status == 1201 && buf[0] != 0) {
            result.mapped.push((drive, from_wide_null(&buf)));
        } else if letter >= 'D'
            && mask != 0
            && mask & (1 << (letter as u8 - b'A')) == 0
            && status == 2250
        {
            result.free.push(letter);
        }
    }
    result
}

fn share_path(raw: &str) -> Result<(String, PathBuf), String> {
    let path = raw.trim().replace('/', "\\");
    let invalid = r"\\server\share\folder";
    let mut parts = path
        .strip_prefix(r"\\")
        .ok_or(invalid)?
        .trim_end_matches('\\')
        .split('\\');
    let server = parts.next().ok_or(invalid)?;
    let share = parts.next().ok_or(invalid)?;
    let mut sub = PathBuf::new();
    for part in std::iter::once(server)
        .chain(std::iter::once(share))
        .chain(parts)
    {
        if part.is_empty()
            || part.ends_with(['.', ' '])
            || part.contains([':', '<', '>', '"', '|', '?', '*'])
            || part.chars().any(char::is_control)
        {
            return Err(invalid.into());
        }
        sub.push(part);
    }
    let root = format!(r"\\{server}\{share}");
    let tail = sub
        .strip_prefix(Path::new(server).join(share))
        .map_err(|_| invalid)?
        .to_owned();
    Ok((root, tail))
}

/// With no mapping or credentials, use the signed-in Windows identity.
/// WNet does not replace an occupied drive letter. Never retry by removing
/// someone else's existing mapping or stored login.
pub(crate) fn connect(
    path: &str,
    letter: Option<char>,
    user: &str,
    password: &str,
) -> Result<PathBuf, String> {
    let (share, tail) = share_path(path)?;
    if letter.is_some_and(|ch| !ch.is_ascii_uppercase())
        || user.contains('\0')
        || password.contains('\0')
    {
        return Err("Invalid account or drive letter".into());
    }
    let mut root = PathBuf::from(&share);
    if letter.is_some() || !user.is_empty() || !password.is_empty() {
        let mut local = letter.map(|c| to_wide_null(format!("{c}:")));
        let mut remote = to_wide_null(&share);
        let login = to_wide_null(user);
        let mut secret = to_wide_null(password);
        let info = NETRESOURCEW {
            dwScope: 0,
            dwType: RESOURCETYPE_DISK,
            dwDisplayType: 0,
            dwUsage: 0,
            lpLocalName: local.as_mut().map_or(null_mut(), |v| v.as_mut_ptr()),
            lpRemoteName: remote.as_mut_ptr(),
            lpComment: null_mut(),
            lpProvider: null_mut(),
        };
        let result = unsafe {
            WNetAddConnection2W(
                &info,
                if password.is_empty() {
                    null()
                } else {
                    secret.as_ptr()
                },
                if user.is_empty() {
                    null()
                } else {
                    login.as_ptr()
                },
                CONNECT_TEMPORARY,
            )
        };
        secret.fill(0);
        if result != 0 {
            return Err(std::io::Error::from_raw_os_error(result as i32).to_string());
        }
        if let Some(c) = letter {
            root = PathBuf::from(format!(r"{c}:\"));
        }
    }
    let target = root.join(tail);
    if !std::fs::metadata(&target)
        .map_err(|e| format!("{} · {e}", target.display()))?
        .is_dir()
    {
        return Err(format!("{} · Not a folder", target.display()));
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mapped_and_free_letter_lists_are_disjoint_and_exclude_local_disks() {
        let list = drives();
        let mask = unsafe { GetLogicalDrives() };
        for c in list.free {
            assert!(('D'..='Z').contains(&c));
            assert_eq!(mask & (1 << (c as u8 - b'A')), 0);
            assert!(!list.mapped.iter().any(|(drive, _)| drive.starts_with(c)));
        }
    }
    #[test]
    fn unc_mapping_only_maps_the_share() {
        assert_eq!(
            share_path(r"\\NAS\Photos\2026\香港\").unwrap(),
            (r"\\NAS\Photos".to_string(), PathBuf::from(r"2026\香港"))
        );
        assert_eq!(
            share_path("//server/share").unwrap(),
            (r"\\server\share".into(), PathBuf::new())
        );
        assert_eq!(
            share_path(r"\\192.168.1.10\Team A$").unwrap().0,
            r"\\192.168.1.10\Team A$"
        );
    }
    #[test]
    fn unc_rejects_device_paths_relative_paths_and_traversal() {
        for p in [
            r"\\.\c:",
            r"\\?\UNC\host\share",
            r"\\host",
            r"\\host\share\..",
            r"foo\bar",
            r"\\host\share\C:\file",
            r"\\host\\share",
        ] {
            assert!(share_path(p).is_err(), "{p}");
        }
    }
}
