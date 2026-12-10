//! Untrusted file-name handling shared by the receive paths.
//!
//! Both the OpenDrop P2P receiver and the Quick Share receiver take file names
//! from a peer. Separators and `..` are handled by the callers (they need to
//! preserve directory structure), so this module only deals with a *single*
//! path component: control characters, characters Windows forbids, reserved
//! device names, trailing dots/spaces and length limits.

/// Longest component most filesystems accept, in bytes.
const MAX_COMPONENT_BYTES: usize = 255;

/// Windows refuses to create files with these stems, even with an extension.
const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn is_windows_reserved(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    WINDOWS_RESERVED.contains(&upper.as_str())
}

fn truncate_bytes(value: &mut String) {
    if value.len() <= MAX_COMPONENT_BYTES {
        return;
    }
    let mut end = MAX_COMPONENT_BYTES;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value.truncate(end);
}

/// Turn a single peer-supplied component into something safe to create on any
/// platform. Returns `None` when nothing usable is left.
///
/// This is deliberately lossy: the receive path has no manifest to match
/// against, so replacing a forbidden character is better than dropping the
/// file. The P2P path uses [`is_safe_component`] instead because its names must
/// still match the offer the user approved.
pub fn sanitize_component(raw: &str) -> Option<String> {
    // Defend in depth: callers split separators, but a stray one must never
    // turn into a directory component.
    let raw = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    if raw.contains('\0') {
        return None;
    }

    let cleaned: String = raw
        .chars()
        .map(|character| {
            if character.is_control() {
                '_'
            } else {
                match character {
                    '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
                    other => other,
                }
            }
        })
        .collect();

    // Windows ignores a trailing dot or space, so `evil.txt.` and `evil.txt`
    // would collide; trimming keeps the on-disk name predictable.
    let mut cleaned = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return None;
    }

    let stem = cleaned.split('.').next().unwrap_or(&cleaned);
    if is_windows_reserved(stem) {
        cleaned.insert(0, '_');
    }

    truncate_bytes(&mut cleaned);
    // Truncation can expose a trailing dot again.
    while cleaned.ends_with('.') || cleaned.ends_with(' ') {
        cleaned.pop();
    }
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return None;
    }
    Some(cleaned)
}

/// Whether a component can be written safely *on the current platform* without
/// renaming it. Used by the P2P path, whose names are part of the manifest.
pub fn is_safe_component(component: &str) -> bool {
    if component.is_empty() || component == "." || component == ".." {
        return false;
    }
    if component.contains('\0') || component.chars().any(char::is_control) {
        return false;
    }
    if component.len() > MAX_COMPONENT_BYTES {
        return false;
    }

    #[cfg(windows)]
    {
        if component.contains(':')
            || component
                .chars()
                .any(|character| matches!(character, '<' | '>' | '"' | '|' | '?' | '*'))
            || component.ends_with('.')
            || component.ends_with(' ')
        {
            return false;
        }
        let stem = component.split('.').next().unwrap_or(component);
        if is_windows_reserved(stem) {
            return false;
        }
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_directories_and_parent_escapes() {
        assert_eq!(
            sanitize_component("../../etc/passwd").as_deref(),
            Some("passwd")
        );
        assert_eq!(
            sanitize_component(r"folder\file.txt").as_deref(),
            Some("file.txt")
        );
        assert_eq!(sanitize_component(".."), None);
        assert_eq!(sanitize_component("."), None);
        assert_eq!(sanitize_component(""), None);
    }

    #[test]
    fn replaces_control_and_reserved_characters() {
        assert_eq!(sanitize_component("a\0b").as_deref(), None);
        assert_eq!(sanitize_component("a\nb").as_deref(), Some("a_b"));
        assert_eq!(sanitize_component("a:b?c*d").as_deref(), Some("a_b_c_d"));
    }

    #[test]
    fn escapes_windows_device_names() {
        assert_eq!(sanitize_component("CON").as_deref(), Some("_CON"));
        assert_eq!(sanitize_component("con.txt").as_deref(), Some("_con.txt"));
        assert_eq!(sanitize_component("COM7").as_deref(), Some("_COM7"));
        assert_eq!(
            sanitize_component("console.txt").as_deref(),
            Some("console.txt")
        );
    }

    #[test]
    fn trims_trailing_dots_and_spaces() {
        assert_eq!(
            sanitize_component("report.pdf.  ").as_deref(),
            Some("report.pdf")
        );
        assert_eq!(
            sanitize_component("   spaced.txt   ").as_deref(),
            Some("spaced.txt")
        );
    }

    #[test]
    fn truncates_on_a_character_boundary() {
        let long = "é".repeat(MAX_COMPONENT_BYTES);
        let sanitized = sanitize_component(&long).expect("non-empty");
        assert!(sanitized.len() <= MAX_COMPONENT_BYTES);
        assert!(sanitized.is_char_boundary(sanitized.len()));
    }

    #[test]
    fn local_safety_keeps_ordinary_names() {
        assert!(is_safe_component("report.pdf"));
        assert!(is_safe_component("folder name.txt"));
        assert!(is_safe_component("naïve.txt"));
        assert!(!is_safe_component(""));
        assert!(!is_safe_component(".."));
        assert!(!is_safe_component("nul\0byte"));
        assert!(!is_safe_component("line\nbreak"));
    }
}
