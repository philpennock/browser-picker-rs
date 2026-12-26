//! Reading files that other people and programs write.

use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result};
use std::path::Path;

/// For files that other programs write, such as a browser's `Local State`:
/// far more than they hold, as losing profiles over a tight limit would be
/// worse than a slow read.
pub const OTHERS_MAX: u64 = 64 * 1024 * 1024;

/// The whole of a regular file (or of one that a symlink leads to), or an
/// error if it's over `max` bytes. The path could lead anywhere, so its type
/// is checked before opening it: a pipe would block, and a device never end.
pub fn read_regular(path: &Path, max: u64) -> Result<Vec<u8>> {
    if !path.metadata()?.is_file() {
        return Err(Error::other("not a regular file"));
    }
    read_any(path, max)
}

/// As `read_regular`, for a path that may be a pipe on purpose. The size is
/// found by reading, as pipes and some files don't give a true one.
pub fn read_any(path: &Path, max: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut data)?;
    if data.len() as u64 > max {
        let e = format!("too big (over {} MiB)", max / (1024 * 1024));
        return Err(Error::new(ErrorKind::FileTooLarge, e));
    }
    Ok(data)
}

pub fn text(data: Vec<u8>) -> Result<String> {
    String::from_utf8(data).map_err(|e| Error::new(ErrorKind::InvalidData, e.utf8_error()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_is_the_largest_size_read() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f");
        std::fs::write(&f, "abcd").unwrap();
        assert_eq!(read_regular(&f, 4).unwrap(), b"abcd");
        let e = read_regular(&f, 3).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::FileTooLarge);
        // Files in /proc say they're empty, so only reading shows the size.
        let e = read_regular("/proc/self/status".as_ref(), 8).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::FileTooLarge);
    }

    #[test]
    fn bad_text_and_missing_files_keep_their_kinds() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f");
        let kind = |f| read_regular(f, 9).and_then(text).unwrap_err().kind();
        assert_eq!(kind(&f), ErrorKind::NotFound);
        std::fs::write(&f, b"\xff").unwrap();
        assert_eq!(kind(&f), ErrorKind::InvalidData);
    }
}
