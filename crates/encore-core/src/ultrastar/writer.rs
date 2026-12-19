use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

static COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Error, Debug)]
pub enum SongWriterError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("No target path specified for SongWriter")]
    NoPath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileEncoding {
    Utf8,
    Latin1,
}

#[derive(Debug, Clone)]
struct LineEntry {
    /// Raw bytes of the line, including its line terminator.
    raw_bytes: Vec<u8>,
    /// Header tag information: (normalized uppercase tag name without '#', trimmed value).
    header: Option<(String, String)>,
    /// The line terminator bytes (b"\r\n", b"\n", or b"").
    terminator: Vec<u8>,
    /// Whether this line is recognized as part of the song body (notes, breaks, player switches, end).
    is_body: bool,
}

/// Normalizes tag names to uppercase with any leading '#' stripped.
pub fn normalize_tag_name(tag: &str) -> String {
    tag.trim().trim_start_matches('#').to_uppercase()
}

/// Checks if two tag names refer to the same tag, handling UltraStar aliases:
/// - Case-insensitive comparison
/// - #MP3 and #AUDIO are treated as one tag
/// - #PREVIEW and #PREVIEWSTART are treated as one tag
pub fn tags_match(a: &str, b: &str) -> bool {
    let a_norm = normalize_tag_name(a);
    let b_norm = normalize_tag_name(b);
    if a_norm == b_norm {
        return true;
    }
    if (a_norm == "MP3" || a_norm == "AUDIO") && (b_norm == "MP3" || b_norm == "AUDIO") {
        return true;
    }
    if (a_norm == "PREVIEW" || a_norm == "PREVIEWSTART")
        && (b_norm == "PREVIEW" || b_norm == "PREVIEWSTART")
    {
        return true;
    }
    false
}

fn split_lines(raw: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut lines = Vec::new();
    let mut start = 0;
    let len = raw.len();
    let mut i = 0;
    while i < len {
        if raw[i] == b'\n' {
            let content = &raw[start..i];
            let term = &raw[i..=i];
            lines.push((content, term));
            i += 1;
            start = i;
        } else if raw[i] == b'\r' {
            if i + 1 < len && raw[i + 1] == b'\n' {
                let content = &raw[start..i];
                let term = &raw[i..=i + 1];
                lines.push((content, term));
                i += 2;
                start = i;
            } else {
                let content = &raw[start..i];
                let term = &raw[i..=i];
                lines.push((content, term));
                i += 1;
                start = i;
            }
        } else {
            i += 1;
        }
    }
    if start < len {
        lines.push((&raw[start..len], &b""[..]));
    }
    lines
}

fn decode_bytes_lossy(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    bytes.iter().map(|&b| b as char).collect()
}

fn parse_line_metadata(content: &[u8]) -> (Option<(String, String)>, bool) {
    let text = decode_bytes_lossy(content);
    let trimmed_start = text.trim_start_matches([' ', '\t']);

    if trimmed_start.is_empty() {
        return (None, false);
    }

    if let Some(stripped) = trimmed_start.strip_prefix('#') {
        if let Some((tag, val)) = stripped.split_once(':') {
            let tag = tag.trim().to_uppercase();
            let val = val.trim().to_string();
            return (Some((tag, val)), false);
        }
        return (None, false);
    }

    let upper = trimmed_start.to_uppercase();
    if upper == "P1"
        || upper == "P 1"
        || upper == "P2"
        || upper == "P 2"
        || upper == "P3"
        || upper == "P 3"
    {
        return (None, true);
    }

    if let Some(':' | '*' | 'F' | 'f' | 'R' | 'r' | 'G' | 'g' | '-' | 'E' | 'e') =
        trimmed_start.chars().next()
    {
        return (None, true);
    }

    (None, false)
}

fn encode_str(s: &str, encoding: FileEncoding) -> Vec<u8> {
    match encoding {
        FileEncoding::Utf8 => s.as_bytes().to_vec(),
        FileEncoding::Latin1 => {
            let mut out = Vec::with_capacity(s.len());
            for c in s.chars() {
                if (c as u32) <= 0xFF {
                    out.push(c as u8);
                } else {
                    let mut buf = [0u8; 4];
                    let sub = c.encode_utf8(&mut buf);
                    out.extend_from_slice(sub.as_bytes());
                }
            }
            out
        }
    }
}

fn atomic_write(
    dest: &Path,
    bytes: &[u8],
    fault_after_write: Option<&dyn Fn() -> std::io::Result<()>>,
) -> Result<(), SongWriterError> {
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    if !parent.as_os_str().is_empty() && !parent.exists() {
        std::fs::create_dir_all(parent)?;
    }

    let file_stem = dest.file_name().and_then(|s| s.to_str()).unwrap_or("song");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = std::process::id();
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_name = format!(".{}.tmp.{}.{}.{}", file_stem, pid, now, count);
    let temp_path = parent.join(temp_name);

    let write_res = (|| -> Result<(), std::io::Error> {
        use std::io::Write;
        let mut file = std::fs::File::create(&temp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        if let Some(fault) = fault_after_write {
            fault()?;
        }
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&temp_path);
        return Err(SongWriterError::Io(e));
    }

    if let Err(e) = std::fs::rename(&temp_path, dest) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(SongWriterError::Io(e));
    }

    Ok(())
}

/// In-place header-only editor for UltraStar `.txt` song files.
///
/// Preserves line endings (\r\n vs \n), encoding (UTF-8 with or without BOM, and legacy Latin-1),
/// and leaves all unmodified lines untouched byte-for-byte.
pub struct SongWriter {
    path: Option<PathBuf>,
    lines: Vec<LineEntry>,
    has_bom: bool,
    encoding: FileEncoding,
    default_terminator: Vec<u8>,
}

impl SongWriter {
    /// Opens and parses a song txt file from the filesystem.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, SongWriterError> {
        let path_ref = path.as_ref();
        let bytes = std::fs::read(path_ref)?;
        let mut writer = Self::from_bytes(&bytes);
        writer.path = Some(path_ref.to_path_buf());
        Ok(writer)
    }

    /// Parses song lines and encoding metadata from a raw byte buffer.
    pub fn from_bytes(raw: &[u8]) -> Self {
        let has_bom = raw.starts_with(&[0xEF, 0xBB, 0xBF]);
        let body_bytes = if has_bom { &raw[3..] } else { raw };

        let encoding = if std::str::from_utf8(body_bytes).is_ok() {
            FileEncoding::Utf8
        } else {
            FileEncoding::Latin1
        };

        let default_terminator = if raw.windows(2).any(|w| w == b"\r\n") {
            b"\r\n".to_vec()
        } else {
            b"\n".to_vec()
        };

        let raw_lines = split_lines(body_bytes);
        let mut lines = Vec::with_capacity(raw_lines.len());

        for (content, term) in raw_lines {
            let mut line_bytes = Vec::with_capacity(content.len() + term.len());
            line_bytes.extend_from_slice(content);
            line_bytes.extend_from_slice(term);

            let (header, is_body) = parse_line_metadata(content);

            lines.push(LineEntry {
                raw_bytes: line_bytes,
                header,
                terminator: term.to_vec(),
                is_body,
            });
        }

        Self {
            path: None,
            lines,
            has_bom,
            encoding,
            default_terminator,
        }
    }

    /// Returns the target path if opened via `open`.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Sets the target path for subsequent `write` calls.
    pub fn set_path(&mut self, path: impl AsRef<Path>) {
        self.path = Some(path.as_ref().to_path_buf());
    }

    /// Returns whether the file had a UTF-8 BOM.
    pub fn has_bom(&self) -> bool {
        self.has_bom
    }

    /// Returns the detected file encoding.
    pub fn encoding(&self) -> FileEncoding {
        self.encoding
    }

    /// Returns whether a matching tag exists.
    pub fn has_tag(&self, tag: &str) -> bool {
        self.get_tag(tag).is_some()
    }

    /// Returns the current value of the given tag, if present.
    pub fn get_tag(&self, tag: &str) -> Option<&str> {
        let norm = normalize_tag_name(tag);
        for line in &self.lines {
            if let Some((ref line_tag, ref val)) = line.header {
                if tags_match(line_tag, &norm) {
                    return Some(val.as_str());
                }
            }
        }
        None
    }

    /// Removes all occurrences of a header tag (and its aliases, e.g. #MP3 / #AUDIO).
    ///
    /// Leaves every other byte of the file unchanged. Returns `true` if any line was removed.
    pub fn remove_tag(&mut self, tag: &str) -> bool {
        let norm_tag = normalize_tag_name(tag);
        let mut removed = false;
        self.lines.retain(|line| {
            if let Some((ref line_tag, _)) = line.header {
                if tags_match(line_tag, &norm_tag) {
                    removed = true;
                    return false;
                }
            }
            true
        });
        removed
    }

    /// Sets a header tag's value.
    ///
    /// If an existing line for this tag (or alias, e.g. #MP3 when setting #AUDIO) exists,
    /// it is replaced in place, preserving that line's line ending.
    ///
    /// If no matching line exists, a new line is added immediately after the last header line
    /// before any song body lines, using the file's primary line ending.
    pub fn set_tag(&mut self, tag: &str, value: &str) {
        let norm_tag = normalize_tag_name(tag);
        let trimmed_val = value.trim();
        let formatted = format!("#{}:{}", norm_tag, trimmed_val);

        // Find existing matching header line(s)
        let mut first_match_idx = None;
        let mut other_matching_indices = Vec::new();

        for (idx, line) in self.lines.iter().enumerate() {
            if let Some((ref line_tag, _)) = line.header {
                if tags_match(line_tag, &norm_tag) {
                    if first_match_idx.is_none() {
                        first_match_idx = Some(idx);
                    } else {
                        other_matching_indices.push(idx);
                    }
                }
            }
        }

        if let Some(match_idx) = first_match_idx {
            let term = if self.lines[match_idx].terminator.is_empty() {
                self.default_terminator.clone()
            } else {
                self.lines[match_idx].terminator.clone()
            };

            let mut new_raw = encode_str(&formatted, self.encoding);
            new_raw.extend_from_slice(&term);

            self.lines[match_idx] = LineEntry {
                raw_bytes: new_raw,
                header: Some((norm_tag, trimmed_val.to_string())),
                terminator: term,
                is_body: false,
            };

            // Remove any subsequent duplicate or alias lines
            for idx in other_matching_indices.into_iter().rev() {
                self.lines.remove(idx);
            }
        } else {
            // Insert after last header line
            let insert_idx = self.find_insertion_point();
            let term = self.default_terminator.clone();

            let mut new_raw = encode_str(&formatted, self.encoding);
            new_raw.extend_from_slice(&term);

            let new_entry = LineEntry {
                raw_bytes: new_raw,
                header: Some((norm_tag, trimmed_val.to_string())),
                terminator: term,
                is_body: false,
            };

            if insert_idx < self.lines.len() {
                self.lines.insert(insert_idx, new_entry);
            } else {
                self.lines.push(new_entry);
            }
        }
    }

    fn find_insertion_point(&mut self) -> usize {
        let first_body = self.lines.iter().position(|l| l.is_body);
        let search_limit = first_body.unwrap_or(self.lines.len());

        let mut last_header = None;
        for i in (0..search_limit).rev() {
            if self.lines[i].header.is_some() {
                last_header = Some(i);
                break;
            }
        }

        match last_header {
            Some(idx) => {
                if self.lines[idx].terminator.is_empty() {
                    self.lines[idx].terminator = self.default_terminator.clone();
                    self.lines[idx]
                        .raw_bytes
                        .extend_from_slice(&self.default_terminator);
                }
                idx + 1
            }
            None => 0,
        }
    }

    /// Serializes the file content to raw bytes, preserving UTF-8 BOM if present
    /// and keeping unmodified lines identical byte-for-byte.
    pub fn to_bytes(&self) -> Vec<u8> {
        let total_capacity = if self.has_bom { 3 } else { 0 }
            + self.lines.iter().map(|l| l.raw_bytes.len()).sum::<usize>();
        let mut out = Vec::with_capacity(total_capacity);
        if self.has_bom {
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        }
        for line in &self.lines {
            out.extend_from_slice(&line.raw_bytes);
        }
        out
    }

    /// Writes the modified content atomically to the path opened with `open`.
    pub fn write(&self) -> Result<(), SongWriterError> {
        match &self.path {
            Some(p) => self.write_to(p),
            None => Err(SongWriterError::NoPath),
        }
    }

    /// Writes the modified content atomically to the specified path.
    pub fn write_to(&self, path: impl AsRef<Path>) -> Result<(), SongWriterError> {
        let dest = path.as_ref();
        let bytes = self.to_bytes();
        atomic_write(dest, &bytes, None)
    }

    /// Convenience helper to remove a tag from a file in-place and atomically.
    pub fn remove_tag_in_file(path: impl AsRef<Path>, tag: &str) -> Result<bool, SongWriterError> {
        let path = path.as_ref();
        let mut writer = Self::open(path)?;
        let removed = writer.remove_tag(tag);
        if removed {
            writer.write()?;
        }
        Ok(removed)
    }

    /// Convenience helper to set a tag on a file in-place and atomically.
    pub fn set_tag_in_file(
        path: impl AsRef<Path>,
        tag: &str,
        value: &str,
    ) -> Result<(), SongWriterError> {
        let path = path.as_ref();
        let mut writer = Self::open(path)?;
        writer.set_tag(tag, value);
        writer.write()
    }

    #[cfg(test)]
    pub fn write_to_with_fault(
        &self,
        path: impl AsRef<Path>,
        fault: &dyn Fn() -> std::io::Result<()>,
    ) -> Result<(), SongWriterError> {
        let dest = path.as_ref();
        let bytes = self.to_bytes();
        atomic_write(dest, &bytes, Some(fault))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_remove_video_lf_leaves_other_bytes_unchanged() {
        let original = b"#TITLE:Song Title\n#ARTIST:Artist Name\n#VIDEO:clip.mp4\n#BPM:120.0\n#GAP:1000\n: 0 4 60 Hel-\n: 4 4 62 lo \nE\n";
        let expected = b"#TITLE:Song Title\n#ARTIST:Artist Name\n#BPM:120.0\n#GAP:1000\n: 0 4 60 Hel-\n: 4 4 62 lo \nE\n";

        let mut writer = SongWriter::from_bytes(original);
        assert!(writer.has_tag("VIDEO"));
        let removed = writer.remove_tag("VIDEO");
        assert!(removed);
        assert!(!writer.has_tag("VIDEO"));

        let result = writer.to_bytes();
        assert_eq!(result, expected);

        // Verify byte-for-byte prefix and suffix
        let video_pos = original
            .windows(b"#VIDEO:clip.mp4\n".len())
            .position(|w| w == b"#VIDEO:clip.mp4\n")
            .unwrap();
        let prefix = &original[..video_pos];
        let suffix = &original[video_pos + b"#VIDEO:clip.mp4\n".len()..];
        assert_eq!(&result[..prefix.len()], prefix);
        assert_eq!(&result[prefix.len()..], suffix);
    }

    #[test]
    fn test_remove_video_crlf_leaves_other_bytes_unchanged() {
        let original = b"#TITLE:Song Title\r\n#ARTIST:Artist Name\r\n#VIDEO:clip.mp4\r\n#BPM:120.0\r\n: 0 4 60 La\r\nE\r\n";
        let expected =
            b"#TITLE:Song Title\r\n#ARTIST:Artist Name\r\n#BPM:120.0\r\n: 0 4 60 La\r\nE\r\n";

        let mut writer = SongWriter::from_bytes(original);
        assert!(writer.has_tag("VIDEO"));
        let removed = writer.remove_tag("VIDEO");
        assert!(removed);
        assert!(!writer.has_tag("VIDEO"));

        let result = writer.to_bytes();
        assert_eq!(result, expected);

        // Check CRLF is intact on all remaining lines
        assert!(result
            .windows(2)
            .all(|w| w != b"\n" || original.contains(&b'\r')));
    }

    #[test]
    fn test_remove_video_bom_leaves_other_bytes_unchanged() {
        let bom = &[0xEF, 0xBB, 0xBF];
        let mut original = Vec::new();
        original.extend_from_slice(bom);
        original.extend_from_slice(
            b"#TITLE:Song Title\n#VIDEO:clip.mp4\n#ARTIST:Artist Name\n: 0 4 60 La\nE\n",
        );

        let mut expected = Vec::new();
        expected.extend_from_slice(bom);
        expected.extend_from_slice(b"#TITLE:Song Title\n#ARTIST:Artist Name\n: 0 4 60 La\nE\n");

        let mut writer = SongWriter::from_bytes(&original);
        assert!(writer.has_bom());
        assert!(writer.has_tag("VIDEO"));
        let removed = writer.remove_tag("VIDEO");
        assert!(removed);

        let result = writer.to_bytes();
        assert_eq!(result, expected);
        assert!(result.starts_with(bom));
    }

    #[test]
    fn test_remove_video_first_line_after_bom() {
        let bom = &[0xEF, 0xBB, 0xBF];
        let mut original = Vec::new();
        original.extend_from_slice(bom);
        original.extend_from_slice(
            b"#VIDEO:clip.mp4\n#TITLE:Song Title\n#ARTIST:Artist Name\n: 0 4 60 La\nE\n",
        );

        let mut expected = Vec::new();
        expected.extend_from_slice(bom);
        expected.extend_from_slice(b"#TITLE:Song Title\n#ARTIST:Artist Name\n: 0 4 60 La\nE\n");

        let mut writer = SongWriter::from_bytes(&original);
        assert!(writer.has_bom());
        let removed = writer.remove_tag("VIDEO");
        assert!(removed);

        let result = writer.to_bytes();
        assert_eq!(result, expected);
        assert!(result.starts_with(bom));
    }

    #[test]
    fn test_remove_video_latin1_leaves_other_bytes_unchanged() {
        // Construct Latin-1 bytes with non-UTF8 characters
        // 'ä' = 0xE4, 'ö' = 0xF6, 'ü' = 0xFC, 'ß' = 0xDF
        let mut original = Vec::new();
        original.extend_from_slice(b"#TITLE:M");
        original.push(0xE4); // ä
        original.extend_from_slice(b"dchen & J");
        original.push(0xE4); // ä
        original.extend_from_slice(b"ger\n");

        original.extend_from_slice(b"#VIDEO:clip.mp4\n");

        original.extend_from_slice(b"#ARTIST:K");
        original.push(0xFC); // ü
        original.extend_from_slice(b"nstler\n");

        original.extend_from_slice(b": 0 4 60 Gr");
        original.push(0xFC); // ü
        original.extend_from_slice(b"-\n: 4 4 62 ");
        original.push(0xDF); // ß
        original.extend_from_slice(b"e\nE\n");

        let mut expected = Vec::new();
        expected.extend_from_slice(b"#TITLE:M");
        expected.push(0xE4);
        expected.extend_from_slice(b"dchen & J");
        expected.push(0xE4);
        expected.extend_from_slice(b"ger\n");

        expected.extend_from_slice(b"#ARTIST:K");
        expected.push(0xFC);
        expected.extend_from_slice(b"nstler\n");

        expected.extend_from_slice(b": 0 4 60 Gr");
        expected.push(0xFC);
        expected.extend_from_slice(b"-\n: 4 4 62 ");
        expected.push(0xDF);
        expected.extend_from_slice(b"e\nE\n");

        let mut writer = SongWriter::from_bytes(&original);
        assert_eq!(writer.encoding(), FileEncoding::Latin1);
        let removed = writer.remove_tag("VIDEO");
        assert!(removed);

        let result = writer.to_bytes();
        assert_eq!(result, expected);

        // Verify Latin-1 special bytes are byte-for-byte identical
        assert!(result.contains(&0xE4));
        assert!(result.contains(&0xFC));
        assert!(result.contains(&0xDF));
    }

    #[test]
    fn test_set_cover_replaces_existing_line_in_place() {
        let original = b"#TITLE:Song Title\n#COVER:old_cover.png\n#ARTIST:Artist Name\n#BPM:120\n: 0 4 60 La\nE\n";
        let expected = b"#TITLE:Song Title\n#COVER:new_cover.jpg\n#ARTIST:Artist Name\n#BPM:120\n: 0 4 60 La\nE\n";

        let mut writer = SongWriter::from_bytes(original);
        assert_eq!(writer.get_tag("COVER"), Some("old_cover.png"));
        writer.set_tag("COVER", "new_cover.jpg");
        assert_eq!(writer.get_tag("COVER"), Some("new_cover.jpg"));

        let result = writer.to_bytes();
        assert_eq!(result, expected);
    }

    #[test]
    fn test_set_cover_case_insensitive_replace() {
        let original =
            b"#TITLE:Song Title\n#cover: old_cover.png\n#ARTIST:Artist Name\n: 0 4 60 La\nE\n";
        let expected =
            b"#TITLE:Song Title\n#COVER:new_cover.jpg\n#ARTIST:Artist Name\n: 0 4 60 La\nE\n";

        let mut writer = SongWriter::from_bytes(original);
        writer.set_tag("#cover", "new_cover.jpg");

        let result = writer.to_bytes();
        assert_eq!(result, expected);
    }

    #[test]
    fn test_set_cover_adds_after_last_header_line_when_none() {
        let original = b"#TITLE:Song Title\n#ARTIST:Artist Name\n#BPM:120\n\n: 0 4 60 La\nE\n";
        let expected = b"#TITLE:Song Title\n#ARTIST:Artist Name\n#BPM:120\n#COVER:cover.jpg\n\n: 0 4 60 La\nE\n";

        let mut writer = SongWriter::from_bytes(original);
        assert!(!writer.has_tag("COVER"));
        writer.set_tag("COVER", "cover.jpg");
        assert_eq!(writer.get_tag("COVER"), Some("cover.jpg"));

        let result = writer.to_bytes();
        assert_eq!(result, expected);
    }

    #[test]
    fn test_set_cover_adds_after_last_header_crlf() {
        let original =
            b"#TITLE:Song Title\r\n#ARTIST:Artist Name\r\n#BPM:120\r\n: 0 4 60 La\r\nE\r\n";
        let expected = b"#TITLE:Song Title\r\n#ARTIST:Artist Name\r\n#BPM:120\r\n#COVER:cover.jpg\r\n: 0 4 60 La\r\nE\r\n";

        let mut writer = SongWriter::from_bytes(original);
        writer.set_tag("COVER", "cover.jpg");

        let result = writer.to_bytes();
        assert_eq!(result, expected);
    }

    #[test]
    fn test_set_audio_on_mp3_replaces_line_without_second_one() {
        let original = b"#TITLE:Song Title\n#MP3:song.mp3\n#BPM:120\n: 0 4 60 La\nE\n";
        let expected = b"#TITLE:Song Title\n#AUDIO:audio.ogg\n#BPM:120\n: 0 4 60 La\nE\n";

        let mut writer = SongWriter::from_bytes(original);
        assert!(writer.has_tag("AUDIO")); // alias match
        assert!(writer.has_tag("MP3"));
        assert_eq!(writer.get_tag("AUDIO"), Some("song.mp3"));

        writer.set_tag("AUDIO", "audio.ogg");

        assert_eq!(writer.get_tag("AUDIO"), Some("audio.ogg"));
        assert_eq!(writer.get_tag("MP3"), Some("audio.ogg"));

        let result = writer.to_bytes();
        assert_eq!(result, expected);

        // Ensure exactly one AUDIO/MP3 line exists
        let audio_count = result
            .windows(b"#AUDIO:".len())
            .filter(|w| *w == b"#AUDIO:")
            .count();
        let mp3_count = result
            .windows(b"#MP3:".len())
            .filter(|w| *w == b"#MP3:")
            .count();
        assert_eq!(audio_count, 1);
        assert_eq!(mp3_count, 0);
    }

    #[test]
    fn test_set_mp3_on_audio_replaces_line_without_second_one() {
        let original = b"#TITLE:Song Title\n#AUDIO:song.ogg\n#BPM:120\n: 0 4 60 La\nE\n";
        let expected = b"#TITLE:Song Title\n#MP3:track.mp3\n#BPM:120\n: 0 4 60 La\nE\n";

        let mut writer = SongWriter::from_bytes(original);
        writer.set_tag("MP3", "track.mp3");

        let result = writer.to_bytes();
        assert_eq!(result, expected);
    }

    #[test]
    fn test_remove_audio_removes_mp3() {
        let original = b"#TITLE:Song Title\n#MP3:song.mp3\n#BPM:120\n: 0 4 60 La\nE\n";
        let expected = b"#TITLE:Song Title\n#BPM:120\n: 0 4 60 La\nE\n";

        let mut writer = SongWriter::from_bytes(original);
        let removed = writer.remove_tag("AUDIO");
        assert!(removed);

        let result = writer.to_bytes();
        assert_eq!(result, expected);
    }

    #[test]
    fn test_write_fails_halfway_leaves_original_untouched() {
        let temp_dir = std::env::temp_dir().join(format!("encore_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let file_path = temp_dir.join("test_song.txt");

        let original_bytes =
            b"#TITLE:Original Song\n#VIDEO:video.mp4\n#ARTIST:Artist\n: 0 4 60 La\nE\n";
        std::fs::write(&file_path, original_bytes).expect("Failed to write test file");

        let mut writer = SongWriter::open(&file_path).expect("Failed to open test file");
        writer.remove_tag("VIDEO");
        writer.set_tag("COVER", "cover.jpg");

        // Simulate write failure halfway
        let fault = || -> std::io::Result<()> {
            Err(std::io::Error::other(
                "simulated failure halfway through write",
            ))
        };

        let err = writer.write_to_with_fault(&file_path, &fault);
        assert!(
            err.is_err(),
            "Write should have failed due to fault injection"
        );

        // Verify the original file is 100% untouched
        let on_disk_bytes = std::fs::read(&file_path).expect("Original file should still exist");
        assert_eq!(
            on_disk_bytes, original_bytes,
            "Original file content must be completely untouched after failed write"
        );

        // Verify no leftover temp files in directory
        let entries: Vec<_> = std::fs::read_dir(&temp_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".test_song.txt.tmp")
            })
            .collect();
        assert!(
            entries.is_empty(),
            "Temp files must be cleaned up on failure"
        );

        // Clean up test dir
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_atomic_write_success() {
        let temp_dir =
            std::env::temp_dir().join(format!("encore_test_success_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let file_path = temp_dir.join("song.txt");

        let original_bytes = b"#TITLE:Original\n#VIDEO:old.mp4\n#ARTIST:Singer\n";
        std::fs::write(&file_path, original_bytes).unwrap();

        let mut writer = SongWriter::open(&file_path).unwrap();
        writer.remove_tag("VIDEO");
        writer.set_tag("COVER", "new.jpg");
        writer.write().unwrap();

        let new_bytes = std::fs::read(&file_path).unwrap();
        let expected = b"#TITLE:Original\n#ARTIST:Singer\n#COVER:new.jpg\n";
        assert_eq!(new_bytes, expected);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_convenience_helpers() {
        let temp_dir =
            std::env::temp_dir().join(format!("encore_test_conv_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let file_path = temp_dir.join("song.txt");

        let original_bytes = b"#TITLE:Original\n#VIDEO:old.mp4\n#ARTIST:Singer\n";
        std::fs::write(&file_path, original_bytes).unwrap();

        let removed = SongWriter::remove_tag_in_file(&file_path, "VIDEO").unwrap();
        assert!(removed);
        let bytes_after_remove = std::fs::read(&file_path).unwrap();
        assert_eq!(bytes_after_remove, b"#TITLE:Original\n#ARTIST:Singer\n");

        SongWriter::set_tag_in_file(&file_path, "COVER", "art.jpg").unwrap();
        let bytes_after_set = std::fs::read(&file_path).unwrap();
        assert_eq!(
            bytes_after_set,
            b"#TITLE:Original\n#ARTIST:Singer\n#COVER:art.jpg\n"
        );

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
