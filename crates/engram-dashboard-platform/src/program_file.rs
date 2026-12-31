//! What a program file says of itself — the subsystem of a Windows executable, read from its PE header. No OS call and no OS branch: the
//!   format is the same wherever the file is read; a file that is no PE image is an error.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// The subsystem an executable was linked for. `Windowed` programs get no console from the system; `Other` = native, EFI and the like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subsystem {
    Windowed,
    Console,
    Other(u16),
}

/// Reads the subsystem of the program file `path`. `Err` = the file cannot be read (an app execution alias, a refused access) or is no
///   PE image (`InvalidData`) — the caller decides what an unknown program is.
// ADR-0604
pub fn subsystem(path: &Path) -> io::Result<Subsystem> {
    subsystem_in(&mut File::open(path)?)
}

fn subsystem_in(image: &mut (impl Read + Seek)) -> io::Result<Subsystem> {
    // PE format: the DOS header names the PE header's place at 0x3c; behind the signature (4) and the COFF header (20) stands the
    //   optional header, whose `Subsystem` is at 68 in both of its forms (PE32, PE32+).
    const PE_OFFSET_AT: usize = 0x3c;
    const OPTIONAL_AT: usize = 4 + 20;
    const SUBSYSTEM_AT: usize = OPTIONAL_AT + 68;
    const WINDOWS_GUI: u16 = 2;
    const WINDOWS_CUI: u16 = 3;

    let mut dos = [0u8; PE_OFFSET_AT + 4];
    image.read_exact(&mut dos)?;
    if !dos.starts_with(b"MZ") {
        return Err(not_an_image("no DOS header"));
    }
    let at = u32::from_le_bytes([dos[0x3c], dos[0x3d], dos[0x3e], dos[0x3f]]);
    image.seek(SeekFrom::Start(u64::from(at)))?;
    let mut pe = [0u8; SUBSYSTEM_AT + 2];
    image.read_exact(&mut pe)?;
    if !pe.starts_with(b"PE\0\0") {
        return Err(not_an_image("no PE header"));
    }
    if !matches!(
        u16::from_le_bytes([pe[OPTIONAL_AT], pe[OPTIONAL_AT + 1]]),
        0x10b | 0x20b
    ) {
        return Err(not_an_image("no optional header"));
    }
    Ok(
        match u16::from_le_bytes([pe[SUBSYSTEM_AT], pe[SUBSYSTEM_AT + 1]]) {
            WINDOWS_GUI => Subsystem::Windowed,
            WINDOWS_CUI => Subsystem::Console,
            other => Subsystem::Other(other),
        },
    )
}

fn not_an_image(why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("not a program file: {why}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn image(magic: u16, subsystem: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x80 + 4 + 20 + 70];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
        bytes[0x98..0x9a].copy_from_slice(&magic.to_le_bytes());
        bytes[0x98 + 68..0x98 + 70].copy_from_slice(&subsystem.to_le_bytes());
        bytes
    }

    #[test]
    fn both_header_forms_name_their_subsystem() {
        for magic in [0x10b, 0x20b] {
            for (number, meant) in [
                (2, Subsystem::Windowed),
                (3, Subsystem::Console),
                (1, Subsystem::Other(1)),
            ] {
                let read = subsystem_in(&mut Cursor::new(image(magic, number))).expect("an image");
                assert_eq!(read, meant, "{magic:#x} {number}");
            }
        }
    }

    #[test]
    fn what_is_no_image_is_an_error_and_no_answer() {
        let mut no_signature = image(0x20b, 2);
        no_signature[0x80] = b'X';
        let mut far = image(0x20b, 2);
        far[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        for bytes in [
            Vec::new(),
            b"MZ".to_vec(),
            vec![b'x'; 4096],
            no_signature,
            image(0x107, 2),
            far,
        ] {
            assert!(subsystem_in(&mut Cursor::new(bytes)).is_err());
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_systems_own_programs_answer() {
        let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot"))
            .join("System32");
        for (name, meant) in [
            ("cmd.exe", Subsystem::Console),
            ("ping.exe", Subsystem::Console),
            ("notepad.exe", Subsystem::Windowed),
            // Why the console host needs a rule of its own ([`crate::process::is_console_host`]).
            ("conhost.exe", Subsystem::Windowed),
        ] {
            let read = subsystem(&system.join(name)).expect(name);
            assert_eq!(read, meant, "{name}");
        }
    }
}
