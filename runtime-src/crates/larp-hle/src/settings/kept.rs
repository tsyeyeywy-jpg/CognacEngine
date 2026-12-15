//! The files a player's choices are kept in (`settings.ini`, `menu_style.ini`,
//! `controls.ini`), through a power cut too.
//!
//! A change was written to a new file that took the old one's place at once.
//! The change of the name reached the disk before the text did: a power cut
//! in the seconds after left a file of the right name and length full of
//! zeros, or one of no length. The next start took it for a file without a
//! single choice, and the first change in the menu made that final.
//!
//! After VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! crates/larp-hle/src/settings.rs.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Puts `text` in place of the file at `path`: written to a new file beside
/// it, which is on the disk before it takes the place. Whatever stops the
/// program or the PC, `path` has the old text or the new one. If it cannot
/// be written the old file stays as it is. (The flush takes about half a
/// millisecond on the reference PC's drives.)
pub(crate) fn write(path: &Path, text: &str) -> io::Result<()> {
    // One at a time: the new file has one name.
    static WRITING: Mutex<()> = Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let new = path.with_extension("ini.new");
    let written = std::fs::File::create(&new).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    written.and_then(|()| std::fs::rename(&new, path)).inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

/// Where a damaged file is kept: `settings.ini.damaged`.
fn kept_as(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".damaged");
    name.into()
}

/// The bytes of the file at `path`. One that a power cut has left full of
/// zeros (or with zeros where the rest of its text was), and unless `empty`
/// is a player's right also one without a byte, is moved to `<name>.damaged`
/// with a line in the log, and is not found from then on: the defaults are
/// used, as where there is no file yet.
pub(crate) fn read(path: &Path, empty: bool) -> io::Result<Vec<u8>> {
    let bytes = std::fs::read(path)?;
    let what = if bytes.is_empty() && !empty {
        "it is empty"
    } else if zeros(&bytes) {
        "it has zeros in place of its text"
    } else {
        return Ok(bytes);
    };
    let kept = kept_as(path);
    match std::fs::rename(path, &kept) {
        Ok(()) => {
            tracing::warn!(
                "{} is damaged, {what}, as a power cut can leave it: the defaults are used; it is kept as {}",
                path.display(),
                kept.display()
            );
            Err(io::ErrorKind::NotFound.into())
        }
        // (Not "not found": nobody is to write over it at the start.)
        Err(e) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("it is damaged, {what}, as a power cut can leave it, and could not be moved aside: {e}"),
        )),
    }
}

/// Whether text of these bytes has a character 0, which nobody types: in
/// UTF-16, told by its byte order mark, that is a whole word of zeros.
fn zeros(bytes: &[u8]) -> bool {
    match bytes {
        [0xFF, 0xFE, rest @ ..] | [0xFE, 0xFF, rest @ ..] => rest.chunks_exact(2).any(|c| c == [0, 0]),
        _ => bytes.contains(&0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cognac-kept-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_is_replaced_whole_or_not_at_all() {
        let dir = folder("write");
        let path = dir.join("settings.ini");
        write(&path, "a = 1\n").unwrap();
        write(&path, "b = 2\n").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"b = 2\n");
        assert_eq!(names(&dir), ["settings.ini"]);
        // The new file cannot be made (a folder has its name): the old text stays.
        std::fs::create_dir(dir.join("settings.ini.new")).unwrap();
        assert!(write(&path, "c = 3\n").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"b = 2\n");
        std::fs::remove_dir(dir.join("settings.ini.new")).unwrap();
        // It cannot take the place (a folder is there): it is not left behind.
        std::fs::create_dir(dir.join("menu_style.ini")).unwrap();
        assert!(write(&dir.join("menu_style.ini"), "c = 3\n").is_err());
        assert_eq!(names(&dir), ["menu_style.ini", "settings.ini"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_a_power_cut_emptied_is_kept_aside_and_then_not_found() {
        let dir = folder("read");
        let path = dir.join("settings.ini");
        let kept = dir.join("settings.ini.damaged");
        let utf16 = |text: &str| [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let mut torn = b"vsync = off\r\n".to_vec();
        torn.extend([0; 500]);
        let mut torn_utf16: Vec<u8> = utf16("vsync = off\r\n");
        torn_utf16.extend([0; 500]);
        for damaged in [vec![0; 4096], torn, torn_utf16, Vec::new()] {
            std::fs::write(&path, &damaged).unwrap();
            assert_eq!(read(&path, false).unwrap_err().kind(), io::ErrorKind::NotFound);
            // The last damaged one is kept, as it was.
            assert_eq!(std::fs::read(&kept).unwrap(), damaged);
            assert_eq!(names(&dir), ["settings.ini.damaged"]);
            assert_eq!(read(&path, false).unwrap_err().kind(), io::ErrorKind::NotFound);
        }
        std::fs::remove_file(&kept).unwrap();
        // Nothing is wrong with these.
        for good in [b"vsync = off\r\n".to_vec(), b"; r\xE9glages\n".to_vec(), utf16("vsync = off\r\n"), vec![0xFF, 0xFE]] {
            std::fs::write(&path, &good).unwrap();
            assert_eq!(read(&path, false).unwrap(), good);
        }
        std::fs::write(&path, "").unwrap();
        assert!(read(&path, true).unwrap().is_empty());
        assert_eq!(names(&dir), ["settings.ini"]);
        // It cannot be moved aside (a folder that is not empty has the name): it stays, and is not "not found".
        std::fs::create_dir_all(kept.join("in")).unwrap();
        std::fs::write(&path, [0; 8]).unwrap();
        assert_eq!(read(&path, true).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(std::fs::read(&path).unwrap(), [0; 8]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
