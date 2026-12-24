//! Read-only access to text files too large to load whole, following MDViewer's large-file view.
//!
//! A background thread records a checkpoint every `K` lines (about 1.3 MB per 10 million lines).
//! Visible lines are read on demand from the nearest checkpoint, and search streams through the
//! file, so memory use does not grow with the file.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// When the application streams a file instead of loading it into memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StreamMode {
    /// Stream files larger than the threshold, and every file over the load limit.
    #[default]
    Auto,
    /// Stream every source file opened for reading.
    Always,
    /// Never stream by default. Files over the load limit are still streamed, because they cannot be loaded.
    Off,
}

impl StreamMode {
    pub const ALL: [StreamMode; 3] = [StreamMode::Auto, StreamMode::Always, StreamMode::Off];
    pub fn label(self) -> &'static str {
        match self {
            StreamMode::Auto => "Automatic",
            StreamMode::Always => "Always",
            StreamMode::Off => "Off",
        }
    }
    /// Whether a file of `len` bytes is streamed, given the threshold in mebibytes.
    pub fn streams(self, len: u64, threshold_mb: u32) -> bool {
        len > crate::fsx::MAX_TEXT_BYTES
            || match self {
                StreamMode::Always => true,
                StreamMode::Off => false,
                StreamMode::Auto => len > u64::from(threshold_mb.max(1)) * 1024 * 1024,
            }
    }
}

/// Checkpoint spacing in lines.
const K: u64 = 64;
/// Longer lines are cut for display.
pub const MAX_LINE_BYTES: usize = 16 * 1024;

/// A file being indexed, or indexed, line by line.
pub struct BigFile {
    pub path: PathBuf,
    pub len: u64,
    /// Modification time when opened; a save refuses to overwrite a file changed since.
    pub modified: Option<std::time::SystemTime>,
    checkpoints: Mutex<Vec<u64>>,
    newlines: AtomicU64,
    scanned: AtomicU64,
    ends_with_newline: AtomicBool,
    done: AtomicBool,
    cancel: AtomicBool,
    error: Mutex<Option<String>>,
}

impl BigFile {
    /// Start indexing `path` in the background.
    pub fn open(path: &Path) -> std::io::Result<Arc<BigFile>> {
        let meta = std::fs::metadata(path)?;
        let len = meta.len();
        let f = Arc::new(BigFile {
            path: path.to_path_buf(),
            len,
            modified: meta.modified().ok(),
            checkpoints: Mutex::new(vec![0]),
            newlines: AtomicU64::new(0),
            scanned: AtomicU64::new(0),
            ends_with_newline: AtomicBool::new(false),
            done: AtomicBool::new(len == 0),
            cancel: AtomicBool::new(false),
            error: Mutex::new(None),
        });
        if len > 0 {
            let worker = Arc::downgrade(&f);
            let path = path.to_path_buf();
            std::thread::Builder::new().name("line-index".into()).spawn(move || {
                if let Err(e) = scan(&path, &worker) {
                    if let Some(f) = worker.upgrade() {
                        *f.error.lock().unwrap() = Some(e.to_string());
                        f.done.store(true, Ordering::Release);
                    }
                }
            })?;
        }
        Ok(f)
    }

    /// Index synchronously; for tests and command-line use.
    pub fn open_blocking(path: &Path) -> std::io::Result<Arc<BigFile>> {
        let f = BigFile::open(path)?;
        while !f.done() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        match f.error() {
            Some(e) => Err(std::io::Error::other(e)),
            None => Ok(f),
        }
    }

    pub fn done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }
    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }
    /// Fraction of the file indexed so far.
    pub fn progress(&self) -> f32 {
        if self.done() || self.len == 0 { 1.0 } else { self.scanned.load(Ordering::Relaxed) as f32 / self.len as f32 }
    }
    /// Complete lines known so far; final once `done()`. A trailing newline does not start an extra line.
    pub fn lines(&self) -> usize {
        let n = self.newlines.load(Ordering::Acquire);
        let partial = self.done() && self.len > 0 && !self.ends_with_newline.load(Ordering::Acquire);
        (n + u64::from(partial)) as usize
    }

    fn reader_at(&self, line: u64) -> std::io::Result<BufReader<File>> {
        let at = self.checkpoints.lock().unwrap().get((line / K) as usize).copied().unwrap_or(0);
        let mut f = File::open(&self.path)?;
        f.seek(SeekFrom::Start(at))?;
        let mut r = BufReader::with_capacity(64 * 1024, f);
        let mut skip = line - line / K * K;
        let mut buf = Vec::new();
        while skip > 0 && read_capped(&mut r, &mut buf)?.is_some() {
            skip -= 1;
        }
        Ok(r)
    }

    /// Read lines `range` (0-based), each cut to `MAX_LINE_BYTES` and decoded leniently.
    /// The second value is true when the line was cut.
    pub fn read_lines(&self, range: std::ops::Range<usize>) -> std::io::Result<Vec<(String, bool)>> {
        let end = range.end.min(self.lines());
        if range.start >= end {
            return Ok(vec![]);
        }
        let mut r = self.reader_at(range.start as u64)?;
        let mut out = Vec::with_capacity(end - range.start);
        let mut buf = Vec::new();
        for _ in range.start..end {
            match read_capped(&mut r, &mut buf)? {
                Some(cut) => out.push((String::from_utf8_lossy(&buf).into_owned(), cut)),
                None => break,
            }
        }
        Ok(out)
    }

    /// First line after `from` (0-based) containing `query`, wrapping around; `None` if there is none.
    /// Case is ignored for ASCII letters. Stops early when `stop` is set.
    pub fn find(&self, query: &str, from: usize, backwards: bool, stop: &AtomicBool) -> std::io::Result<Option<usize>> {
        let q = query.to_ascii_lowercase();
        if q.is_empty() {
            return Ok(None);
        }
        let total = self.lines();
        let hits = |a: usize, b: usize, last: bool| -> std::io::Result<Option<usize>> {
            let mut r = self.reader_at(a as u64)?;
            let mut buf = Vec::new();
            let mut found = None;
            for line in a..b {
                if stop.load(Ordering::Relaxed) || read_capped(&mut r, &mut buf)?.is_none() {
                    break;
                }
                if String::from_utf8_lossy(&buf).to_ascii_lowercase().contains(&q) {
                    found = Some(line);
                    if !last {
                        break;
                    }
                }
            }
            Ok(found)
        };
        let from = from.min(total);
        Ok(if backwards {
            match hits(0, from, true)? {
                Some(l) => Some(l),
                None => hits(from, total, true)?,
            }
        } else {
            match hits((from + 1).min(total), total, false)? {
                Some(l) => Some(l),
                None => hits(0, (from + 1).min(total), false)?,
            }
        })
    }
}

/// Line edits for a streamed file: line index (0-based, in the file as opened) to the lines replacing it.
/// An empty list deletes the line; several lines insert after it.
pub type Edits = std::collections::BTreeMap<usize, Vec<String>>;

impl BigFile {
    /// Write the file with `edits` applied, streaming from the original so memory stays small whatever its size.
    /// Refuses if the file changed since it was opened. The new file is written beside it and swapped in
    /// only once complete, so a failed save leaves the original untouched. No backup copy is kept.
    pub fn save(&self, edits: &Edits) -> std::io::Result<()> {
        use std::io::{BufWriter, Write};
        let meta = std::fs::metadata(&self.path)?;
        if meta.len() != self.len || meta.modified().ok() != self.modified {
            return Err(std::io::Error::other("the file changed on disk since it was opened; reopen it and edit again"));
        }
        let dir = self.path.parent().ok_or_else(|| std::io::Error::other("file has no folder"))?;
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let tmp = dir.join(format!(".tmp-{name}-{}", std::process::id()));
        let result = (|| {
            let mut r = BufReader::with_capacity(1 << 20, File::open(&self.path)?);
            let mut w = BufWriter::with_capacity(1 << 20, File::create(&tmp)?);
            let mut line = Vec::new();
            let mut i = 0usize;
            let default_end: &[u8] = b"\n";
            loop {
                line.clear();
                if r.read_until(b'\n', &mut line)? == 0 {
                    break;
                }
                match edits.get(&i) {
                    None => w.write_all(&line)?,
                    Some(new) => {
                        let end: &[u8] = if line.ends_with(b"\r\n") {
                            b"\r\n"
                        } else if line.ends_with(b"\n") {
                            b"\n"
                        } else {
                            b""
                        };
                        let between = if end.is_empty() { default_end } else { end };
                        for (k, text) in new.iter().enumerate() {
                            w.write_all(text.as_bytes())?;
                            w.write_all(if k + 1 == new.len() { end } else { between })?;
                        }
                    }
                }
                i += 1;
            }
            let mut f = w.into_inner().map_err(|e| e.into_error())?;
            f.flush()?;
            f.sync_all()?;
            Ok::<(), std::io::Error>(())
        })();
        if let Err(e) = result {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        std::fs::rename(&tmp, &self.path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    }
}

impl Drop for BigFile {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Read one line into `buf` without its line ending, keeping at most `MAX_LINE_BYTES`.
/// Returns whether it was cut, or `None` at the end of the file.
fn read_capped(r: &mut impl BufRead, buf: &mut Vec<u8>) -> std::io::Result<Option<bool>> {
    buf.clear();
    let mut any = false;
    let mut cut = false;
    loop {
        let chunk = r.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        any = true;
        let (take, newline) = match chunk.iter().position(|&b| b == b'\n') {
            Some(i) => (i, true),
            None => (chunk.len(), false),
        };
        let room = MAX_LINE_BYTES.saturating_sub(buf.len());
        cut |= take > room;
        buf.extend_from_slice(&chunk[..take.min(room)]);
        r.consume(take + usize::from(newline));
        if newline {
            break;
        }
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    Ok(any.then_some(cut))
}

fn scan(path: &Path, worker: &std::sync::Weak<BigFile>) -> std::io::Result<()> {
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut pos = 0u64;
    let mut newlines = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        let Some(f) = worker.upgrade() else { return Ok(()) };
        if f.cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        // Only the length seen at opening is indexed, so a growing file stays consistent.
        let n = n.min((f.len - pos) as usize);
        if n == 0 {
            f.done.store(true, Ordering::Release);
            return Ok(());
        }
        let mut cps = Vec::new();
        for (i, _) in buf[..n].iter().enumerate().filter(|(_, b)| **b == b'\n') {
            newlines += 1;
            if newlines % K == 0 {
                cps.push(pos + i as u64 + 1);
            }
        }
        f.checkpoints.lock().unwrap().extend_from_slice(&cps);
        f.ends_with_newline.store(buf[n - 1] == b'\n', Ordering::Release);
        f.newlines.store(newlines, Ordering::Release);
        pos += n as u64;
        f.scanned.store(pos, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_reads_and_finds_lines() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.lean");
        let mut text = String::new();
        for i in 0..200_000 {
            text += &format!("theorem t{i} : True := trivial\r\n");
        }
        text += &"x".repeat(20_000); // a long last line without a newline
        std::fs::write(&p, &text).unwrap();
        let f = BigFile::open_blocking(&p).unwrap();
        assert_eq!(f.lines(), 200_001);
        let r = f.read_lines(199_998..200_005).unwrap();
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].0, "theorem t199998 : True := trivial");
        assert_eq!(f.read_lines(65..66).unwrap()[0].0, "theorem t65 : True := trivial");
        assert_eq!(r[2].0.len(), MAX_LINE_BYTES);
        assert!(r[2].1 && !r[0].1);
        let no = AtomicBool::new(false);
        assert_eq!(f.find("T150000 ", 10, false, &no).unwrap(), Some(150_000));
        assert_eq!(f.find("t5 ", 100, false, &no).unwrap(), Some(5), "wraps around");
        assert_eq!(f.find("t7 ", 100, true, &no).unwrap(), Some(7));
        assert_eq!(f.find("absent", 0, false, &no).unwrap(), None);
    }

    #[test]
    fn trailing_newline_and_empty_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, "a\nb\n").unwrap();
        let f = BigFile::open_blocking(&p).unwrap();
        assert_eq!(f.lines(), 2);
        assert_eq!(f.read_lines(0..9).unwrap().into_iter().map(|x| x.0).collect::<Vec<_>>(), ["a", "b"]);
        std::fs::write(&p, "").unwrap();
        assert_eq!(BigFile::open_blocking(&p).unwrap().lines(), 0);
    }

    #[test]
    fn saves_edits_by_streaming_without_copies() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f.lean");
        std::fs::write(&p, "a\r\nb\r\nc\r\nd").unwrap();
        let f = BigFile::open_blocking(&p).unwrap();
        let edits: Edits = [(1, vec!["B".into(), "B2".into()]), (2, vec![]), (3, vec!["D".into()])].into();
        f.save(&edits).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "a\r\nB\r\nB2\r\nD");
        // The handle still describes the old file, so a second save is refused instead of overwriting.
        assert!(f.save(&edits).is_err());
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["f.lean"], "no temp files or copies left behind");
    }

    #[test]
    fn modes() {
        let mb = 1024 * 1024;
        assert!(!StreamMode::Auto.streams(mb, 8));
        assert!(StreamMode::Auto.streams(9 * mb, 8));
        assert!(StreamMode::Auto.streams(crate::fsx::MAX_TEXT_BYTES + 1, 4096));
        assert!(StreamMode::Always.streams(10, 8));
        assert!(!StreamMode::Off.streams(9 * mb, 8));
        assert!(StreamMode::Off.streams(crate::fsx::MAX_TEXT_BYTES + 1, 8), "too large to load");
    }
}
