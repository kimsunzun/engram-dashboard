//! Sign-in start values of the current user — the `Run` key Windows starts at sign-in and Task Manager's `StartupApproved\Run`
//! record of the same value name. Key paths are parameters (production = [`RUN_KEY`] · [`APPROVED_KEY`]; tests use a scratch key);
//! value names and their meaning are the caller's. Other systems: every call answers `Unsupported` (the caller keeps its own
//! path there).

// ADR-0455

use std::io;

/// The `HKCU` subkey whose values Windows starts at sign-in.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The `HKCU` subkey where Task Manager records a `Run` value turned off or on (binary, under the same value name).
pub const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
/// The record of a value turned on — the bytes auto-launch 0.5.0 (under `tauri-plugin-autostart`) writes on enable.
pub const APPROVED_ENABLED: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// One value's type and data — two values are equal only when both match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueData {
    /// `REG_SZ` that is valid UTF-16, without its trailing NULs.
    Text(String),
    /// `REG_EXPAND_SZ` that is valid UTF-16, without its trailing NULs — not expanded (Windows expands it when it starts the
    ///   value).
    Expand(String),
    /// Any other type (`kind` = the registry type number), or a string type that is not valid UTF-16 — the stored bytes.
    Raw { kind: u32, bytes: Vec<u8> },
}

/// One value of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupValue {
    pub name: String,
    pub data: ValueData,
}

/// Whether a `StartupApproved` record says "turned off": 8 bytes or more whose last 8 are not all zero (Task Manager writes
///   the time it was turned off there). Text is no record. The same reading as auto-launch 0.5.0 `is_enabled`, so an entry
///   Task Manager turned off reads off here too.
pub fn approval_disabled(data: &ValueData) -> bool {
    match data {
        ValueData::Raw { bytes, .. } => {
            bytes.len() >= 8 && bytes[bytes.len() - 8..].iter().any(|&b| b != 0)
        }
        ValueData::Text(_) | ValueData::Expand(_) => false,
    }
}

/// The values of `HKCU\<key>`; an absent key has none. A value whose name is not valid UTF-16 is left out (no caller can
///   name it).
#[cfg(windows)]
pub fn list_values(key: &str) -> io::Result<Vec<StartupValue>> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS};
    use windows::Win32::System::Registry::{RegEnumValueW, KEY_QUERY_VALUE};

    let Some(key) = Key::open(key, KEY_QUERY_VALUE)? else {
        return Ok(Vec::new());
    };
    /// A value name is at most 16,383 characters (MS "Registry element size limits").
    const NAME_UNITS: usize = 16_384;
    let mut name = vec![0u16; NAME_UNITS];
    let mut data = vec![0u8; 1024];
    let mut values = Vec::new();
    let mut index = 0;
    loop {
        let mut name_len = name.len() as u32;
        let mut data_len = data.len() as u32;
        let mut kind = 0u32;
        // SAFETY: `name` holds `name_len` UTF-16 units and `data` `data_len` bytes; all outlive the call, which writes at most
        //   those sizes and the sizes used (or needed) back.
        let answer = unsafe {
            RegEnumValueW(
                key.0,
                index,
                PWSTR(name.as_mut_ptr()),
                &mut name_len,
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        if answer == ERROR_NO_MORE_ITEMS {
            return Ok(values);
        }
        if answer == ERROR_MORE_DATA {
            let needed = (data_len as usize).max(data.len() * 2);
            data.resize(needed, 0);
            continue;
        }
        check(answer)?;
        index += 1;
        if let Ok(name) = String::from_utf16(&name[..name_len as usize]) {
            values.push(StartupValue {
                name,
                data: decode(kind, &data[..data_len as usize]),
            });
        }
    }
}
#[cfg(not(windows))]
pub fn list_values(_key: &str) -> io::Result<Vec<StartupValue>> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The data of value `name` under `HKCU\<key>` — `None` when the key or the value is absent.
#[cfg(windows)]
pub fn read_value(key: &str, name: &str) -> io::Result<Option<ValueData>> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA};
    use windows::Win32::System::Registry::{RegQueryValueExW, KEY_QUERY_VALUE, REG_VALUE_TYPE};

    let Some(key) = Key::open(key, KEY_QUERY_VALUE)? else {
        return Ok(None);
    };
    let name = crate::fs::wide_nul(name);
    let mut data = vec![0u8; 1024];
    loop {
        let mut len = data.len() as u32;
        let mut kind = REG_VALUE_TYPE(0);
        // SAFETY: `name` is NUL-terminated and `data` holds `len` bytes; both outlive the call, which writes at most `len` bytes
        //   and the size used (or needed) back.
        let answer = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut len),
            )
        };
        if answer == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if answer == ERROR_MORE_DATA {
            let needed = (len as usize).max(data.len() * 2);
            data.resize(needed, 0);
            continue;
        }
        check(answer)?;
        return Ok(Some(decode(kind.0, &data[..len as usize])));
    }
}
#[cfg(not(windows))]
pub fn read_value(_key: &str, _name: &str) -> io::Result<Option<ValueData>> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Writes value `name` under `HKCU\<key>` as `REG_SZ` `text`, creating the key when it is absent.
#[cfg(windows)]
pub fn write_text(key: &str, name: &str, text: &str) -> io::Result<()> {
    use windows::Win32::System::Registry::REG_SZ;
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    Key::create(key)?.set(name, REG_SZ, &bytes)
}
#[cfg(not(windows))]
pub fn write_text(_key: &str, _name: &str, _text: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Writes value `name` under `HKCU\<key>` as `REG_BINARY` `bytes` only when the key exists — `false` = the key is absent and
///   nothing was written (auto-launch 0.5.0 writes its `StartupApproved` record the same way).
#[cfg(windows)]
pub fn write_raw_if_key_exists(key: &str, name: &str, bytes: &[u8]) -> io::Result<bool> {
    use windows::Win32::System::Registry::{KEY_SET_VALUE, REG_BINARY};
    match Key::open(key, KEY_SET_VALUE)? {
        Some(key) => key.set(name, REG_BINARY, bytes).map(|()| true),
        None => Ok(false),
    }
}
#[cfg(not(windows))]
pub fn write_raw_if_key_exists(_key: &str, _name: &str, _bytes: &[u8]) -> io::Result<bool> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Deletes value `name` under `HKCU\<key>`. An absent value or key counts as success.
#[cfg(windows)]
pub fn delete_value(key: &str, name: &str) -> io::Result<()> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{RegDeleteValueW, KEY_SET_VALUE};

    let Some(key) = Key::open(key, KEY_SET_VALUE)? else {
        return Ok(());
    };
    let name = crate::fs::wide_nul(name);
    // SAFETY: `name` is NUL-terminated and outlives the call, which only reads it.
    let answer = unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) };
    if answer == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(answer)
}
#[cfg(not(windows))]
pub fn delete_value(_key: &str, _name: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// An open `HKCU` subkey, closed on drop.
#[cfg(windows)]
struct Key(windows::Win32::System::Registry::HKEY);

#[cfg(windows)]
impl Key {
    /// `None` = the key is absent.
    fn open(
        key: &str,
        access: windows::Win32::System::Registry::REG_SAM_FLAGS,
    ) -> io::Result<Option<Self>> {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
        use windows::Win32::System::Registry::{RegOpenKeyExW, HKEY, HKEY_CURRENT_USER};

        let path = crate::fs::wide_nul(key);
        let mut handle = HKEY(std::ptr::null_mut());
        // SAFETY: `path` is NUL-terminated and outlives the call; `handle` receives the opened key, closed by `Key`'s drop.
        let answer = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                0,
                access,
                &mut handle,
            )
        };
        if answer == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(answer)?;
        Ok(Some(Self(handle)))
    }

    /// Opens the key for writing values, creating it when absent.
    fn create(key: &str) -> io::Result<Self> {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{
            RegCreateKeyExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
        };

        let path = crate::fs::wide_nul(key);
        let mut handle = HKEY(std::ptr::null_mut());
        // SAFETY: `path` is NUL-terminated and outlives the call; `handle` receives the key, closed by `Key`'s drop.
        let answer = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut handle,
                None,
            )
        };
        check(answer)?;
        Ok(Self(handle))
    }

    fn set(
        &self,
        name: &str,
        kind: windows::Win32::System::Registry::REG_VALUE_TYPE,
        bytes: &[u8],
    ) -> io::Result<()> {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::RegSetValueExW;
        let name = crate::fs::wide_nul(name);
        // SAFETY: `name` is NUL-terminated and `bytes` is a live slice; the call only reads both.
        check(unsafe { RegSetValueExW(self.0, PCWSTR(name.as_ptr()), 0, kind, Some(bytes)) })
    }
}

#[cfg(windows)]
impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by `open` or `create` and is closed only here.
        let _ = unsafe { windows::Win32::System::Registry::RegCloseKey(self.0) };
    }
}

#[cfg(windows)]
fn check(answer: windows::Win32::Foundation::WIN32_ERROR) -> io::Result<()> {
    if answer == windows::Win32::Foundation::ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(answer.0 as i32))
    }
}

/// Data of type `kind` as stored — text when it is a string type that decodes as UTF-16.
#[cfg(windows)]
fn decode(kind: u32, bytes: &[u8]) -> ValueData {
    use windows::Win32::System::Registry::{REG_EXPAND_SZ, REG_SZ};
    if (kind == REG_SZ.0 || kind == REG_EXPAND_SZ.0) && bytes.len() % 2 == 0 {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let end = units
            .iter()
            .rposition(|&unit| unit != 0)
            .map_or(0, |last| last + 1);
        if let Ok(text) = String::from_utf16(&units[..end]) {
            return if kind == REG_SZ.0 {
                ValueData::Text(text)
            } else {
                ValueData::Expand(text)
            };
        }
    }
    ValueData::Raw {
        kind,
        bytes: bytes.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binary(bytes: Vec<u8>) -> ValueData {
        ValueData::Raw { kind: 3, bytes }
    }

    #[test]
    fn a_record_is_off_only_when_its_last_eight_bytes_are_not_all_zero() {
        assert!(!approval_disabled(&binary(APPROVED_ENABLED.to_vec())));
        let mut off = APPROVED_ENABLED.to_vec();
        off[0] = 3;
        off[11] = 1;
        assert!(approval_disabled(&binary(off)));
        assert!(
            !approval_disabled(&binary(vec![3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])),
            "flag byte only"
        );
        assert!(
            !approval_disabled(&binary(vec![3, 1, 1])),
            "too short to be a record"
        );
        assert!(!approval_disabled(&ValueData::Text("12345678".into())));
    }

    /// A scratch `HKCU` subkey for one test (never `Run`), deleted with all it holds when dropped — also when an assertion
    ///   fails midway.
    #[cfg(windows)]
    struct ScratchKey(String);

    #[cfg(windows)]
    const SCRATCH_PARENT: &str = r"Software\engram-dashboard-platform-tests";

    #[cfg(windows)]
    impl ScratchKey {
        fn new() -> Self {
            Self(format!(r"{SCRATCH_PARENT}\{}", uuid::Uuid::new_v4()))
        }
    }

    #[cfg(windows)]
    impl Drop for ScratchKey {
        fn drop(&mut self) {
            use windows::core::PCWSTR;
            use windows::Win32::System::Registry::{
                RegDeleteKeyW, RegDeleteTreeW, HKEY_CURRENT_USER,
            };
            let own = crate::fs::wide_nul(&self.0);
            let parent = crate::fs::wide_nul(SCRATCH_PARENT);
            // SAFETY: both paths are NUL-terminated and outlive the calls. Best effort: the parent goes only when no other test's
            //   key is left under it.
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(own.as_ptr()));
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(own.as_ptr()));
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(parent.as_ptr()));
            }
        }
    }

    // ADR-0455: the entry's write, listing, record and delete — and a delete of what is already gone is a success.
    #[cfg(windows)]
    #[test]
    fn values_are_written_listed_read_and_deleted_under_a_scratch_key() {
        let run = ScratchKey::new();
        let approved = ScratchKey::new();
        assert_eq!(
            list_values(&run.0).unwrap(),
            [],
            "an absent key lists nothing"
        );
        assert_eq!(read_value(&run.0, "a").unwrap(), None);
        delete_value(&run.0, "a").expect("deleting under an absent key succeeds");

        let data = r#""C:\Program Files\é app\app.exe" --hidden"#;
        write_text(&run.0, "engram-dashboard::0123456789ab", data).unwrap();
        write_text(&run.0, "other", "x").unwrap();
        let mut listed = list_values(&run.0).unwrap();
        listed.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(
            listed,
            [
                StartupValue {
                    name: "engram-dashboard::0123456789ab".into(),
                    data: ValueData::Text(data.into()),
                },
                StartupValue {
                    name: "other".into(),
                    data: ValueData::Text("x".into()),
                },
            ]
        );
        assert_eq!(
            read_value(&run.0, "engram-dashboard::0123456789ab").unwrap(),
            Some(ValueData::Text(data.into()))
        );

        assert!(
            !write_raw_if_key_exists(&approved.0, "a", &APPROVED_ENABLED).unwrap(),
            "no record without the key"
        );
        assert_eq!(
            list_values(&approved.0).unwrap(),
            [],
            "the key was not created"
        );
        write_text(&approved.0, "placeholder", "").unwrap(); // creates the key
        assert!(write_raw_if_key_exists(&approved.0, "a", &APPROVED_ENABLED).unwrap());
        assert_eq!(
            read_value(&approved.0, "a").unwrap(),
            Some(binary(APPROVED_ENABLED.to_vec()))
        );

        delete_value(&run.0, "engram-dashboard::0123456789ab").unwrap();
        delete_value(&run.0, "engram-dashboard::0123456789ab")
            .expect("an absent value deletes as success");
        delete_value(&approved.0, "a").unwrap();
        assert_eq!(read_value(&approved.0, "a").unwrap(), None);
        assert_eq!(
            list_values(&run.0).unwrap(),
            [StartupValue {
                name: "other".into(),
                data: ValueData::Text("x".into()),
            }]
        );
    }

    /// A value larger than the first buffer is read whole, by both the listing and the single read.
    #[cfg(windows)]
    #[test]
    fn a_long_value_is_read_whole() {
        let key = ScratchKey::new();
        let long = "x".repeat(3000);
        write_text(&key.0, "long", &long).unwrap();
        assert_eq!(
            read_value(&key.0, "long").unwrap(),
            Some(ValueData::Text(long.clone()))
        );
        assert_eq!(
            list_values(&key.0).unwrap(),
            [StartupValue {
                name: "long".into(),
                data: ValueData::Text(long),
            }]
        );
    }

    // ADR-0455: the type travels with the data — a §REG_EXPAND_SZ§ with the same text is not the §REG_SZ§ value.
    #[cfg(windows)]
    #[test]
    fn the_value_type_is_kept_apart_from_its_text() {
        use windows::Win32::System::Registry::REG_EXPAND_SZ;
        let key = ScratchKey::new();
        write_text(&key.0, "v", "x").unwrap();
        let text = read_value(&key.0, "v").unwrap();
        assert_eq!(text, Some(ValueData::Text("x".into())));
        let wide: Vec<u8> = "x\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        Key::create(&key.0)
            .unwrap()
            .set("v", REG_EXPAND_SZ, &wide)
            .unwrap();
        let expand = read_value(&key.0, "v").unwrap();
        assert_eq!(expand, Some(ValueData::Expand("x".into())));
        assert_ne!(text, expand);
        assert_eq!(
            list_values(&key.0).unwrap(),
            [StartupValue {
                name: "v".into(),
                data: ValueData::Expand("x".into()),
            }]
        );
        assert!(write_raw_if_key_exists(&key.0, "b", &[1, 2]).unwrap());
        assert_eq!(read_value(&key.0, "b").unwrap(), Some(binary(vec![1, 2])));
    }

    #[cfg(not(windows))]
    #[test]
    fn every_call_is_unsupported_outside_windows() {
        let unsupported = |e: io::Error| assert_eq!(e.kind(), io::ErrorKind::Unsupported);
        unsupported(list_values("k").unwrap_err());
        unsupported(read_value("k", "n").unwrap_err());
        unsupported(write_text("k", "n", "t").unwrap_err());
        unsupported(write_raw_if_key_exists("k", "n", &[]).unwrap_err());
        unsupported(delete_value("k", "n").unwrap_err());
    }
}
