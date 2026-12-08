//! Setting keys in Dolphin's ini files (`Config/Dolphin.ini`, `Config/GFX.ini`) without touching
//! anything else in them: Dolphin rewrites these files itself, so we only change our keys.

/// `text` with `key = value` in `[section]`: the key's line is replaced if it is there, otherwise
/// the line is added at the end of the section, or a new section is added at the end of the file.
/// Section and key names compare case-insensitively, as Dolphin's do.
pub fn set(text: &str, section: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let new_line = format!("{key} = {value}");
    let mut in_section = false;
    // Index after the last non-empty line of the section, where a new key goes.
    let mut insert_at: Option<usize> = None;
    for i in 0..lines.len() {
        let trimmed = lines[i].trim();
        if let Some(name) = section_name(trimmed) {
            if in_section {
                break; // the next section starts; the key wasn't there
            }
            in_section = name.eq_ignore_ascii_case(section);
            if in_section {
                insert_at = Some(i + 1);
            }
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some(k) = key_name(trimmed).filter(|k| k.eq_ignore_ascii_case(key)) {
            // Keep the file's spelling of the key.
            lines[i] = format!("{k} = {value}");
            return join(lines);
        }
        if !trimmed.is_empty() {
            insert_at = Some(i + 1);
        }
    }
    match insert_at {
        Some(i) => lines.insert(i, new_line),
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{section}]"));
            lines.push(new_line);
        }
    }
    join(lines)
}

/// The value of `key` in `[section]`, if set.
pub fn get<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut in_section = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(name) = section_name(trimmed) {
            in_section = name.eq_ignore_ascii_case(section);
        } else if in_section
            && let Some((k, v)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case(key)
        {
            return Some(v.trim());
        }
    }
    None
}

fn section_name(line: &str) -> Option<&str> {
    line.strip_prefix('[')?.strip_suffix(']').map(str::trim)
}

fn key_name(line: &str) -> Option<&str> {
    if line.starts_with(['#', ';']) {
        return None;
    }
    line.split_once('=').map(|(k, _)| k.trim())
}

fn join(lines: Vec<String>) -> String {
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_adds_and_creates() {
        let text = "[Core]\nCPUThread = True\n\n[Movie]\nDumpFrames = False\n; DumpAudio = True\n\n[DSP]\nVolume = 50\n";
        let t = set(text, "movie", "dumpframes", "True");
        assert_eq!(get(&t, "Movie", "DumpFrames"), Some("True"));
        assert!(t.contains("[Core]\nCPUThread = True\n"), "{t}");
        // A commented-out key doesn't count; the new key goes after the section's last line.
        let t = set(&t, "Movie", "DumpAudio", "True");
        assert!(
            t.contains("[Movie]\nDumpFrames = True\n; DumpAudio = True\nDumpAudio = True\n\n[DSP]"),
            "{t}"
        );
        // A section that isn't there is added at the end.
        let t = set(&t, "Interface", "ShowSeekbar", "False");
        assert!(
            t.ends_with("Volume = 50\n\n[Interface]\nShowSeekbar = False\n"),
            "{t}"
        );
        assert_eq!(get(&t, "DSP", "Volume"), Some("50"));
        assert_eq!(get(&t, "DSP", "Missing"), None);
    }

    #[test]
    fn works_on_an_empty_file() {
        let t = set("", "Settings", "UseFFV1", "False");
        assert_eq!(t, "[Settings]\nUseFFV1 = False\n");
        // Setting the same key again is stable.
        assert_eq!(set(&t, "Settings", "UseFFV1", "False"), t);
    }

    #[test]
    fn windows_line_endings_are_read() {
        let t = set("[A]\r\nx = 1\r\n", "A", "x", "2");
        assert_eq!(get(&t, "A", "x"), Some("2"));
        assert_eq!(t.matches("x =").count(), 1);
    }
}
