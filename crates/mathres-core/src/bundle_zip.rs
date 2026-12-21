//! Portable stored ZIP output. Entries are streamed from the reviewed staging directory.

use crate::fsx::{io, rel, Error, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use walkdir::WalkDir;

fn limit() -> Error {
    Error::Invalid("This project exceeds the ZIP format limits; export it as a folder.".into())
}

fn zip32(value: u64) -> Result<u32> {
    u32::try_from(value).map_err(|_| limit())
}

fn zip16(value: usize) -> Result<u16> {
    u16::try_from(value).map_err(|_| limit())
}

fn header(signature: u32, words: &[u16]) -> Vec<u8> {
    let mut bytes = signature.to_le_bytes().to_vec();
    for word in words {
        bytes.extend(word.to_le_bytes());
    }
    bytes
}

pub fn write(root: &Path, target: &Path) -> Result<()> {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(io(parent))?;
    let mut central = Vec::new();
    let mut count = 0usize;
    let mut block = [0; 64 * 1024];
    for entry in WalkDir::new(root).min_depth(1).sort_by_file_name() {
        let entry = entry.map_err(|e| Error::Invalid(e.to_string()))?;
        let mut name = rel(root, entry.path()).ok_or_else(limit)?;
        let directory = entry.file_type().is_dir();
        if directory {
            name.push('/');
        }
        if !safe_name(name.trim_end_matches('/')) {
            return Err(Error::UnsafePath(name));
        }
        let name_len = zip16(name.len())?;
        let offset = zip32(file.stream_position().map_err(io(target))?)?;
        let flags = 0x800 | if directory { 0 } else { 8 };
        // Stored method, with a data descriptor for regular files.
        file.write_all(&header(0x04034b50, &[20, flags, 0, 0, 33, 0, 0, 0, 0, 0, 0, name_len, 0]))
            .map_err(io(target))?;
        file.write_all(name.as_bytes()).map_err(io(target))?;
        let mut size = 0u64;
        let mut hash = crc32fast::Hasher::new();
        if !directory {
            let mut input = File::open(entry.path()).map_err(io(entry.path()))?;
            loop {
                let n = input.read(&mut block).map_err(io(entry.path()))?;
                if n == 0 {
                    break;
                }
                size += n as u64;
                zip32(size)?;
                hash.update(&block[..n]);
                file.write_all(&block[..n]).map_err(io(target))?;
            }
        }
        let size = zip32(size)?;
        let crc = hash.finalize();
        if !directory {
            file.write_all(&0x08074b50u32.to_le_bytes()).map_err(io(target))?;
            for value in [crc, size, size] {
                file.write_all(&value.to_le_bytes()).map_err(io(target))?;
            }
        }
        central.extend(header(0x02014b50, &[20, 20, flags, 0, 0, 33]));
        for value in [crc, size, size] {
            central.extend(value.to_le_bytes());
        }
        for value in [name_len, 0, 0, 0, 0] {
            central.extend(value.to_le_bytes());
        }
        central.extend((if directory { 0x10u32 } else { 0 }).to_le_bytes());
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
        count += 1;
        zip16(count)?;
    }
    let start = zip32(file.stream_position().map_err(io(target))?)?;
    let size = zip32(central.len() as u64)?;
    let count = zip16(count)?;
    file.write_all(&central).map_err(io(target))?;
    file.write_all(&header(0x06054b50, &[0, 0, count, count])).map_err(io(target))?;
    for value in [size, start] {
        file.write_all(&value.to_le_bytes()).map_err(io(target))?;
    }
    file.write_all(&0u16.to_le_bytes()).map_err(io(target))?;
    file.as_file().sync_all().map_err(io(target))?;
    file.persist_noclobber(target).map_err(|e| io(target)(e.error))?;
    Ok(())
}

/// Read the stored ZIP format produced by MathLedger into a private temporary project.
pub fn unpack(source: &Path) -> Result<tempfile::TempDir> {
    let invalid = || {
        Error::Invalid("Expected an intact MathLedger ZIP export. For other ZIP formats, extract the project and choose its folder.".into())
    };
    let word = |bytes: &[u8], at| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let integer = |bytes: &[u8], at| u32::from(word(bytes, at)) | (u32::from(word(bytes, at + 2)) << 16);
    let mut file = File::open(source).map_err(io(source))?;
    let len = file.metadata().map_err(io(source))?.len();
    if len < 22 || len > u64::from(u32::MAX) {
        return Err(invalid());
    }
    file.seek(SeekFrom::End(-22)).map_err(io(source))?;
    let mut end = [0; 22];
    file.read_exact(&mut end).map_err(io(source))?;
    let count = word(&end, 10);
    let central = u64::from(integer(&end, 16));
    if integer(&end, 0) != 0x06054b50
        || integer(&end, 4) != 0
        || word(&end, 8) != count
        || word(&end, 20) != 0
        || central + u64::from(integer(&end, 12)) != len - 22
    {
        return Err(invalid());
    }
    let folder = tempfile::Builder::new().prefix("mathledger-review-").tempdir().map_err(io(source))?;
    let mut next = central;
    let mut total = 0u64;
    let mut buffer = [0; 64 * 1024];
    let mut paths = std::collections::BTreeSet::new();
    for _ in 0..count {
        file.seek(SeekFrom::Start(next)).map_err(io(source))?;
        let mut record = [0; 46];
        file.read_exact(&mut record).map_err(io(source))?;
        let flags = word(&record, 8);
        let size = u64::from(integer(&record, 24));
        let name_len = usize::from(word(&record, 28));
        next += 46 + name_len as u64 + u64::from(word(&record, 30)) + u64::from(word(&record, 32));
        if next > len - 22
            || integer(&record, 0) != 0x02014b50
            || !matches!(flags, 0x800 | 0x808)
            || word(&record, 10) != 0
            || size != u64::from(integer(&record, 20))
            || word(&record, 34) != 0
        {
            return Err(invalid());
        }
        let mut name = vec![0; name_len];
        file.read_exact(&mut name).map_err(io(source))?;
        let name = std::str::from_utf8(&name).map_err(|_| invalid())?;
        let directory = name.ends_with('/');
        let relative = name.trim_end_matches('/');
        if !safe_name(relative) || !paths.insert(relative.to_lowercase()) {
            return Err(Error::UnsafePath(name.into()));
        }
        let target = crate::fsx::resolve(folder.path(), relative)?;
        if directory {
            if size != 0 {
                return Err(invalid());
            }
            std::fs::create_dir_all(&target).map_err(io(&target))?;
            continue;
        }
        total += size;
        let offset = u64::from(integer(&record, 42));
        if total > central || offset + 30 + name_len as u64 + size > central {
            return Err(invalid());
        }
        file.seek(SeekFrom::Start(offset)).map_err(io(source))?;
        let mut local = [0; 30];
        file.read_exact(&mut local).map_err(io(source))?;
        if integer(&local, 0) != 0x04034b50
            || word(&local, 6) != flags
            || word(&local, 8) != 0
            || usize::from(word(&local, 26)) != name_len
            || word(&local, 28) != 0
        {
            return Err(invalid());
        }
        let mut local_name = vec![0; name_len];
        file.read_exact(&mut local_name).map_err(io(source))?;
        if local_name != name.as_bytes() {
            return Err(invalid());
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        let mut output = File::options().write(true).create_new(true).open(&target).map_err(io(&target))?;
        let mut crc = crc32fast::Hasher::new();
        let mut remaining = size;
        while remaining > 0 {
            let count = remaining.min(buffer.len() as u64) as usize;
            let chunk = &mut buffer[..count];
            file.read_exact(chunk).map_err(io(source))?;
            crc.update(chunk);
            output.write_all(chunk).map_err(io(&target))?;
            remaining -= count as u64;
        }
        if crc.finalize() != integer(&record, 16) {
            return Err(invalid());
        }
    }
    if next != len - 22 {
        return Err(invalid());
    }
    Ok(folder)
}

pub(crate) fn safe_name(path: &str) -> bool {
    path.split('/').all(|part| {
        let base = part.split('.').next().unwrap_or("").to_ascii_lowercase();
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part.contains(['\\', ':', '<', '>', '|', '?', '*', '"'])
            && !part.chars().any(char::is_control)
            && !matches!(base.as_str(), "con" | "prn" | "aux" | "nul" | "conin$" | "conout$")
            && !matches!(
                base.strip_prefix("com").or_else(|| base.strip_prefix("lpt")),
                Some("0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_zip_round_trips_and_rejects_damaged_content() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        std::fs::create_dir_all(root.join(".mathres")).unwrap();
        std::fs::write(root.join(".mathres/file.txt"), "distinct-content").unwrap();
        let archive = temp.path().join("shared.zip");
        write(&root, &archive).unwrap();
        let extracted = unpack(&archive).unwrap();
        assert_eq!(std::fs::read_to_string(extracted.path().join(".mathres/file.txt")).unwrap(), "distinct-content");
        let mut bytes = std::fs::read(&archive).unwrap();
        let at = bytes.windows(b"distinct-content".len()).position(|part| part == b"distinct-content").unwrap();
        bytes[at] ^= 1;
        std::fs::write(&archive, bytes).unwrap();
        assert!(unpack(&archive).is_err());
        for bad in ["../escape", "a/../../escape", "a\\b", "/absolute", "drive:stream", "a/NUL.txt", "a/trailing."] {
            assert!(!safe_name(bad));
        }
    }
}
