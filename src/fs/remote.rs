//! One operation at a time on a background worker. The server is never
//! treated as a local path. Passwords travel to curl on its stdin only.
use super::{batch_rename::validate_windows_filename, staged_output::StagedOutput};
use crate::model::natural_cmp;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

type Result<T> = std::result::Result<T, String>;
const MAX_LIST: u64 = 8 * 1024 * 1024;
const MAX_ITEMS: usize = 50_000;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    #[default]
    Sftp,
    Ftps,
    Ftp,
}
impl Protocol {
    pub fn port(self) -> u16 {
        if self == Self::Sftp {
            22
        } else {
            21
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Sftp => "SFTP",
            Self::Ftp => "FTP",
            Self::Ftps => "FTPS",
        }
    }
}

#[derive(Clone, Default)]
pub struct Account {
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub fingerprint: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: Option<u64>,
}

pub enum Task {
    List,
    Create(String),
    Rename(String, String),
    Delete(Entry),
    Upload(PathBuf),
    Download(Entry, PathBuf),
}

pub struct Outcome {
    pub entries: Vec<Entry>,
    pub downloaded: Option<PathBuf>,
}

fn clean(s: &str) -> bool {
    !s.chars().any(char::is_control)
}
fn valid_name(name: &str) -> bool {
    clean(name) && !matches!(name, "" | "." | "..") && !name.contains(['/', '\\'])
}

pub fn directory(raw: &str) -> Result<String> {
    if !clean(raw) || !raw.starts_with('/') {
        return Err("Expected /folder".into());
    }
    let mut dir = String::new();
    for part in raw.split('/').filter(|s| !s.is_empty()) {
        if !valid_name(part) {
            return Err("Invalid folder name".into());
        }
        dir.push('/');
        dir.push_str(part);
    }
    Ok(if dir.is_empty() { "/".into() } else { dir })
}

pub fn child(parent: &str, name: &str) -> String {
    format!("{}/{}", parent.trim_end_matches('/'), name)
}

fn encode(path: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn host_address(raw: &str) -> Result<String> {
    let h = raw.trim();
    if let Ok(ip) = h.trim_matches(['[', ']']).parse::<std::net::Ipv6Addr>() {
        return Ok(format!("[{ip}]"));
    }
    if h.is_empty()
        || h.len() > 253
        || h.starts_with('-')
        || !h
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
    {
        return Err("Invalid server name".into());
    }
    Ok(h.into())
}

fn pin(raw: &str) -> Result<String> {
    let value = raw
        .trim()
        .strip_prefix("SHA256:")
        .unwrap_or(raw.trim())
        .trim_end_matches('=');
    if value.len() != 43
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/".contains(&b))
    {
        return Err("Expected SHA256 SSH host fingerprint".into());
    }
    Ok(format!("{value}="))
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn curl_path(protocol: Protocol) -> Result<PathBuf> {
    let mut paths = vec![];
    if protocol == Protocol::Sftp {
        for (env, rel) in [
            ("ProgramW6432", r"Git\mingw64\bin\curl.exe"),
            ("ProgramFiles", r"Git\mingw64\bin\curl.exe"),
            ("LOCALAPPDATA", r"Programs\Git\mingw64\bin\curl.exe"),
        ] {
            if let Some(root) = std::env::var_os(env) {
                paths.push(PathBuf::from(root).join(rel));
            }
        }
    }
    if let Some(root) = std::env::var_os("SystemRoot") {
        paths.push(PathBuf::from(root).join(r"System32\curl.exe"));
    }
    for path in paths {
        if !path.is_absolute() || !path.is_file() {
            continue;
        }
        if protocol == Protocol::Sftp {
            let ok = Command::new(&path)
                .args(["-q", "--version"])
                .creation_flags(0x08000000)
                .output()
                .is_ok_and(|out| {
                    String::from_utf8_lossy(&out.stdout)
                        .split_whitespace()
                        .any(|p| p == "sftp")
                });
            if !ok {
                continue;
            }
        }
        return Ok(path);
    }
    Err(if protocol == Protocol::Sftp {
        "SFTP · Install Git for Windows (curl with SFTP)"
    } else {
        "curl.exe unavailable"
    }
    .into())
}

impl Account {
    fn check(&self) -> Result<()> {
        host_address(&self.host)?;
        if self.port == 0
            || self.username.is_empty()
            || self.username.contains(':')
            || !clean(&self.username)
            || !clean(&self.password)
            || self.username.len() + self.password.len() > 4096
        {
            return Err("Invalid port, user or password".into());
        }
        if self.protocol == Protocol::Sftp && !self.fingerprint.trim().is_empty() {
            pin(&self.fingerprint)?;
        }
        Ok(())
    }
    fn url(&self, path: &str) -> Result<String> {
        // FTP paths start with a second slash to make them absolute.
        let (proto, prefix) = if self.protocol == Protocol::Sftp {
            ("sftp", "")
        } else {
            ("ftp", "/")
        };
        Ok(format!(
            "{proto}://{}:{}{prefix}{}",
            host_address(&self.host)?,
            self.port,
            encode(path)
        ))
    }
}

/// Bound output while draining the pipes to avoid deadlocking a child.
fn limited(mut src: impl Read, max: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    (&mut src)
        .take(max + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > max {
        return Err("Response too large".into());
    }
    Ok(data)
}

struct Session<'a> {
    account: &'a Account,
    tool: PathBuf,
    cancel: &'a AtomicBool,
}

// Some Git for Windows curl builds can open only ANSI file names. An ASCII
// alias inside a private working directory avoids opening the wrong file.
// A hard link costs no copy. Other volumes and read-only files need a copy.
fn upload_alias(file: &Path, cancel: &AtomicBool) -> Result<StagedOutput> {
    let alias = StagedOutput::for_tool(&std::env::temp_dir().join("velo-upload.bin"))?;
    let meta = file.symlink_metadata().map_err(|e| e.to_string())?;
    if meta.is_file()
        && !meta.permissions().readonly()
        && std::fs::hard_link(file, alias.path()).is_ok()
    {
        return Ok(alias);
    }
    let mut source = std::fs::File::open(file).map_err(|e| e.to_string())?;
    let mut dest = std::fs::File::create_new(alias.path()).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let len = source.read(&mut buf).map_err(|e| e.to_string())?;
        if len == 0 {
            break;
        }
        dest.write_all(&buf[..len]).map_err(|e| e.to_string())?;
    }
    dest.flush().map_err(|e| e.to_string())?;
    Ok(alias)
}

// libssh2 can intermittently fail the initial key exchange. Match the
// pre-authentication failure exactly. Never replay a transfer after login.
fn retry_initial_exchange(protocol: Protocol, code: Option<i32>, stderr: &[u8]) -> bool {
    protocol == Protocol::Sftp
        && code == Some(2)
        && stderr.trim_ascii()
            == b"curl: (2) Failure establishing ssh session: -8, Unable to exchange encryption keys"
}

impl Session<'_> {
    fn run(
        &self,
        path: &str,
        args: &[String],
        upload: Option<&Path>,
        output: Option<std::fs::File>,
    ) -> Result<Vec<u8>> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let a = self.account;
        let mut cmd = Command::new(&self.tool);
        cmd.creation_flags(0x08000000).args([
            "-q",
            "--config",
            "-",
            "--silent",
            "--show-error",
            "--globoff",
            "--noproxy",
            "*",
            "--connect-timeout",
            "12",
            "--speed-limit",
            "1",
            "--speed-time",
            "45",
            "--proto",
            "=ftp,sftp",
        ]);
        if a.protocol == Protocol::Sftp {
            if !a.fingerprint.trim().is_empty() {
                cmd.arg("--hostpubsha256").arg(pin(&a.fingerprint)?);
            }
        } else {
            cmd.arg("--ftp-skip-pasv-ip");
            if a.protocol == Protocol::Ftps {
                cmd.arg("--ssl-reqd");
            }
        }
        // Git for Windows curl can narrow non-ASCII arguments to the ANSI
        // code page. Keep paths and remote commands on UTF-8 stdin as well.
        let mut config = format!(
            "user = {}\n",
            quoted(&format!("{}:{}", a.username, a.password))
        );
        let _alias;
        if let Some(file) = upload {
            let local = file
                .to_str()
                .filter(|s| clean(s))
                .ok_or("Invalid local path")?;
            if !local.is_ascii() || local.len() > 240 {
                _alias = upload_alias(file, self.cancel)?;
                cmd.current_dir(_alias.path().parent().unwrap());
                config.push_str("upload-file = output.bin\n");
            } else {
                config.push_str(&format!("upload-file = {}\n", quoted(local)));
            }
        }
        for option in args {
            if option == "MLSD" {
                cmd.args(["--request", "MLSD"]);
            } else {
                if !clean(option) {
                    return Err("Invalid remote command".into());
                }
                config.push_str(&format!("quote = {}\n", quoted(option)));
                cmd.arg("--list-only");
            }
        }
        let out = output.map(Stdio::from).unwrap_or_else(Stdio::piped);
        cmd.arg("--url")
            .arg(a.url(path)?)
            .stdin(Stdio::piped())
            .stdout(out)
            .stderr(Stdio::piped());
        self.run_curl(&mut cmd, &config, true)
    }

    fn run_curl(&self, cmd: &mut Command, config: &str, can_retry: bool) -> Result<Vec<u8>> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let mut process = cmd.spawn().map_err(|e| e.to_string())?;
        let write = process.stdin.take().unwrap().write_all(config.as_bytes());
        if let Err(e) = write {
            let _ = process.kill();
            let _ = process.wait();
            return Err(e.to_string());
        }
        let stdout = process.stdout.take();
        let stderr = process.stderr.take().unwrap();
        let out = std::thread::spawn(move || stdout.map_or(Ok(vec![]), |s| limited(s, MAX_LIST)));
        let err = std::thread::spawn(move || limited(stderr, 16 * 1024));
        let status = loop {
            if self.cancel.load(Ordering::Relaxed) {
                let _ = process.kill();
                let _ = process.wait();
                break Err("Cancelled".to_string());
            }
            match process.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => std::thread::sleep(Duration::from_millis(35)),
                Err(e) => {
                    let _ = process.kill();
                    let _ = process.wait();
                    break Err(e.to_string());
                }
            }
        };
        let out = out.join().map_err(|_| "Read failed")??;
        let err = err.join().map_err(|_| "Read failed")??;
        let status = status?;
        let a = self.account;
        if !status.success() {
            if can_retry
                && out.is_empty()
                && retry_initial_exchange(a.protocol, status.code(), &err)
            {
                std::thread::sleep(Duration::from_millis(250));
                return self.run_curl(cmd, config, false);
            }
            let mut msg = String::from_utf8_lossy(&err).trim().to_string();
            if !a.password.is_empty() {
                msg = msg.replace(&a.password, "***");
            }
            if msg.is_empty() {
                msg = "Transfer failed".into();
            }
            return Err(msg);
        }
        Ok(out)
    }

    fn list(&self, dir: &str) -> Result<Vec<Entry>> {
        let path = child(dir, "");
        if self.account.protocol != Protocol::Sftp {
            match self.run(&path, &["MLSD".into()], None, None) {
                Ok(bytes) => return listing(&bytes, true),
                Err(e)
                    if e.contains("500")
                        || e.contains("502")
                        || e.contains("504")
                        || e.contains("curl: (19)") => {}
                Err(e) => return Err(e),
            }
        }
        let data = self.run(&path, &[], None, None)?;
        listing(&data, false)
    }

    fn modify(&self, dir: &str, task: &Task) -> Result<()> {
        let sftp = self.account.protocol == Protocol::Sftp;
        let full = |name: &str| child(dir, name);
        let commands = match task {
            Task::Create(name) => vec![if sftp {
                format!("mkdir {}", quoted(&full(name)))
            } else {
                format!("MKD {}", full(name))
            }],
            Task::Rename(old, new) => {
                if sftp {
                    vec![format!(
                        "rename {} {}",
                        quoted(&full(old)),
                        quoted(&full(new))
                    )]
                } else {
                    vec![format!("RNFR {}", full(old)), format!("RNTO {}", full(new))]
                }
            }
            Task::Delete(entry) => {
                let verb = match (sftp, entry.dir) {
                    (true, true) => "rmdir",
                    (true, false) => "rm",
                    (false, true) => "RMD",
                    (false, false) => "DELE",
                };
                let path = full(&entry.name);
                vec![format!(
                    "{verb} {}",
                    if sftp { quoted(&path) } else { path }
                )]
            }
            _ => return Err("Invalid command".into()),
        };
        self.run(&child(dir, ""), &commands, None, None).map(|_| ())
    }
}

pub fn execute(a: &Account, dir: &str, task: Task, cancel: &AtomicBool) -> Result<Outcome> {
    a.check()?;
    let dir = directory(dir)?;
    let s = Session {
        account: a,
        tool: curl_path(a.protocol)?,
        cancel,
    };
    let mut downloaded = None;
    let entries = s.list(&dir)?;
    let unused = |name: &str| -> Result<()> {
        if !valid_name(name) {
            return Err("Invalid name".into());
        }
        if entries.iter().any(|e| e.name.eq_ignore_ascii_case(name)) {
            return Err(format!("{name} · Already exists"));
        }
        Ok(())
    };
    let existing = |e: &Entry| -> Result<()> {
        if !entries.contains(e) {
            return Err("Listing changed. Refresh.".into());
        }
        Ok(())
    };
    match &task {
        Task::List => {
            return Ok(Outcome {
                entries,
                downloaded,
            })
        }
        Task::Download(e, dest) => {
            existing(e)?;
            if e.dir || !dest.is_absolute() {
                return Err("Select a file and an absolute destination folder".into());
            }
            if !valid_name(&e.name) || super::archive::safe_zip_subpath(&e.name).is_none() {
                return Err("Invalid local file name".into());
            }
            if let Some(err) = validate_windows_filename(&e.name) {
                return Err(err);
            }
            let target = dest.join(&e.name);
            let (stage, file) = StagedOutput::create(&target)?;
            s.run(&child(&dir, &e.name), &[], None, Some(file))?;
            let info = std::fs::metadata(stage.path()).map_err(|e| e.to_string())?;
            if e.size.is_some_and(|size| size != info.len()) {
                return Err("Download size mismatch".into());
            }
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            std::fs::File::options()
                .write(true)
                .open(stage.path())
                .and_then(|file| file.sync_all())
                .map_err(|e| e.to_string())?;
            downloaded = Some(stage.publish(&target, true)?);
            return Ok(Outcome {
                entries,
                downloaded,
            });
        }
        Task::Upload(file) => {
            if !file.is_absolute() || !file.is_file() {
                return Err("Select a local file".into());
            }
            let name = file
                .file_name()
                .and_then(|x| x.to_str())
                .ok_or("Invalid file")?;
            unused(name)?;
            let len = file.metadata().map_err(|e| e.to_string())?.len();
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let tmp = format!("velo-{stamp:x}-{:x}.part", std::process::id());
            unused(&tmp)?;
            let write = (|| -> Result<()> {
                s.run(&child(&dir, &tmp), &[], Some(file), None)?;
                let now = s.list(&dir)?;
                if !now.iter().any(|x| x.name == tmp && x.size == Some(len))
                    || now.iter().any(|x| x.name.eq_ignore_ascii_case(name))
                {
                    return Err("Upload size mismatch or destination already exists".into());
                }
                s.modify(&dir, &Task::Rename(tmp.clone(), name.to_owned()))
            })();
            if let Err(e) = write {
                // Never remove the final name. Some servers complete a rename
                // even if the reply or the following listing is interrupted.
                let cleanup = s.modify(
                    &dir,
                    &Task::Delete(Entry {
                        name: tmp.clone(),
                        dir: false,
                        size: None,
                    }),
                );
                return Err(if cleanup.is_err() {
                    format!("{e} · Check {tmp}")
                } else {
                    e
                });
            }
        }
        Task::Create(name) => {
            unused(name)?;
            s.modify(&dir, &task)?;
        }
        Task::Rename(old, new) => {
            if !entries.iter().any(|e| e.name == *old) {
                return Err("Source missing".into());
            }
            unused(new)?;
            s.modify(&dir, &task)?;
        }
        Task::Delete(e) => {
            existing(e)?;
            s.modify(&dir, &task)?;
        }
    }
    let entries = s
        .list(&dir)
        .map_err(|e| format!("Operation sent. Refresh. {e}"))?;
    Ok(Outcome {
        entries,
        downloaded,
    })
}

fn listing(data: &[u8], mlsd: bool) -> Result<Vec<Entry>> {
    let text = std::str::from_utf8(data).map_err(|_| "Expected UTF-8 file names")?;
    let mut entries = Vec::new();
    for line in text.lines() {
        if line.is_empty() || (!mlsd && line.starts_with("total ")) {
            continue;
        }
        let item = if mlsd {
            parse_mlsd(line)
        } else {
            parse_long(line)
        };
        let Some(entry) = item else {
            return Err("Unsupported directory listing".into());
        };
        if matches!(entry.name.as_str(), "." | "..") {
            continue;
        }
        if !valid_name(&entry.name) {
            return Err("Invalid remote entry".into());
        }
        if entries.len() >= MAX_ITEMS {
            return Err("Folder exceeds 50000 entries".into());
        }
        entries.push(entry);
    }
    entries.sort_unstable_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| natural_cmp(&a.name, &b.name))
    });
    Ok(entries)
}

fn parse_mlsd(line: &str) -> Option<Entry> {
    let (fields, name) = line.split_once(' ')?;
    let mut item = Entry {
        name: name.into(),
        dir: false,
        size: None,
    };
    let mut typed = false;
    for field in fields.split(';').filter(|s| !s.is_empty()) {
        let (key, val) = field.split_once('=')?;
        if key.eq_ignore_ascii_case("type") {
            typed = true;
            item.dir = val.eq_ignore_ascii_case("dir");
            if val.eq_ignore_ascii_case("cdir") || val.eq_ignore_ascii_case("pdir") {
                item.name = ".".into();
            }
        }
        if key.eq_ignore_ascii_case("size") {
            item.size = val.parse().ok();
        }
    }
    typed.then_some(item)
}

fn token<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let (value, tail) = rest.trim_start().split_once(char::is_whitespace)?;
    *rest = tail;
    Some(value)
}

fn parse_long(mut line: &str) -> Option<Entry> {
    let attr = token(&mut line)?;
    if attr.as_bytes().first()?.is_ascii_digit() {
        token(&mut line)?;
        let length = token(&mut line)?;
        let dir = length.eq_ignore_ascii_case("<dir>");
        return Some(Entry {
            name: line.trim_start().into(),
            dir,
            size: length.parse().ok(),
        });
    }
    // Unix LIST and OpenSSH longname. Only split the metadata columns,
    // preserving whitespace inside a filename.
    for _ in 0..3 {
        token(&mut line)?;
    }
    let length = token(&mut line)?.parse().ok()?;
    for _ in 0..3 {
        token(&mut line)?;
    }
    let name = if attr.starts_with('l') {
        line.split(" -> ").next()?
    } else {
        line
    };
    Some(Entry {
        name: name.to_string(),
        dir: attr.starts_with('d'),
        size: (!attr.starts_with('l')).then_some(length),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_initial_sftp_key_exchange_can_be_retried() {
        let failure = b"curl: (2) Failure establishing ssh session: -8, Unable to exchange encryption keys\r\n";
        assert!(retry_initial_exchange(Protocol::Sftp, Some(2), failure));
        assert!(!retry_initial_exchange(Protocol::Ftp, Some(2), failure));
        assert!(!retry_initial_exchange(Protocol::Sftp, Some(18), failure));
        for err in [
            "curl: (2) Host key verification failed",
            "curl: (67) Authentication failure",
            "curl: (2) Transfer failed",
        ] {
            assert!(!retry_initial_exchange(
                Protocol::Sftp,
                Some(2),
                err.as_bytes()
            ));
        }
    }

    #[test]
    fn transfer_uses_absolute_remote_paths_and_rejects_injected_config() {
        let mut a = Account {
            protocol: Protocol::Sftp,
            host: "::1".into(),
            port: 22,
            username: "test".into(),
            ..Default::default()
        };
        assert_eq!(a.url("/a b").unwrap(), "sftp://[::1]:22/a%20b");
        a.protocol = Protocol::Ftp;
        a.port = 21;
        assert_eq!(a.url("/a%b").unwrap(), "ftp://[::1]:21//a%25b");
        a.password = "test\nurl=test".into();
        assert!(a.check().is_err());
        assert_eq!(
            pin(&format!("SHA256:{}", "a".repeat(43))).unwrap(),
            format!("{}=", "a".repeat(43))
        );
    }

    #[test]
    fn upload_alias_is_removed_without_altering_source() {
        let dir = std::env::temp_dir().join(format!("velo-remote-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("試驗 #1.txt");
        std::fs::write(&file, b"demo").unwrap();
        let stage = upload_alias(&file, &AtomicBool::new(false)).unwrap();
        let name = stage.path().to_owned();
        assert_eq!(name.file_name().unwrap(), "output.bin");
        assert_eq!(std::fs::read(&name).unwrap(), b"demo");
        drop(stage);
        assert!(!name.exists());
        assert_eq!(std::fs::read(&file).unwrap(), b"demo");
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn invalid_paths_and_hosts_are_rejected() {
        for h in [
            "ssh://example",
            "host:21",
            "evil@host",
            "host/path",
            "-K",
            "a\nb",
        ] {
            assert!(host_address(h).is_err());
        }
        for p in ["/../file", "/./", "/a\r\nDELE file", "relative", "/a\\b"] {
            assert!(directory(p).is_err());
        }
        assert_eq!(directory("//a//b/").unwrap(), "/a/b");
        assert_eq!(encode("/2026 進度#%"), "/2026%20%E9%80%B2%E5%BA%A6%23%25");
        assert!(pin("SHA256:abc").is_err());
    }
    #[test]
    fn directory_formats_keep_unicode_spaces_and_types() {
        let entries = listing(
            "type=file;size=99; 中文 file.txt\r\ntype=dir; Photos\r\ntype=pdir; ..\r\n".as_bytes(),
            true,
        )
        .unwrap();
        assert_eq!(entries[1].name, "中文 file.txt");
        assert_eq!(entries[1].size, Some(99));
        assert!(entries[0].dir);
        assert_eq!(
            listing(
                b"-rw-r--r-- 1 user users 78 Dec 12 14:32 abc 2026.txt\n",
                false
            )
            .unwrap()[0]
                .name,
            "abc 2026.txt"
        );
        assert!(listing(b"12-10-25  01:00PM  <DIR>   a folder\n", false).unwrap()[0].dir);
        assert!(listing(b"type=file; ../escape", true).is_err());
    }
}
