//! Wire types for favorites. Native I/O lives in
//! `replay_control_core_server::library::favorites`.

use serde::{Deserialize, Serialize};

use crate::game_ref::GameRef;

/// A parsed favorite entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Favorite {
    #[serde(flatten)]
    pub game: GameRef,
    /// The .fav marker filename (e.g., "sega_smd@Sonic.md.fav")
    pub marker_filename: String,
    /// Subfolder within _favorites (empty string if at root)
    pub subfolder: String,
    /// Unix timestamp when the favorite was added (from file mtime)
    pub date_added: u64,
}

/// Criteria for organizing favorites into subfolders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OrganizeCriteria {
    System,
    Genre,
    Players,
    Rating,
    Alphabetical,
    Developer,
    Board,
}

/// Result of an organize or flatten operation.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct OrganizeResult {
    pub organized: usize,
    pub skipped: usize,
}

/// Maximum accepted length of the ROM path stored in a `.fav` marker.
pub const MAX_FAVORITE_MARKER_CONTENT_BYTES: usize = 4096;

/// Maximum accepted marker filename length, matching the common filesystem
/// `NAME_MAX` limit.
const MAX_FAVORITE_MARKER_FILENAME_BYTES: usize = 255;

/// System folder and ROM filename encoded in a `.fav` marker filename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FavoriteMarkerName {
    pub system: String,
    pub rom_filename: String,
}

/// A validated uploaded marker ready to import.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FavoriteImportCandidate {
    /// Canonical marker filename (`<system>@<rom_filename>.fav`).
    pub marker_filename: String,
    pub system: String,
    pub rom_filename: String,
}

/// Why an uploaded `.fav` marker was not added during import.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum FavoriteImportSkip {
    /// Filename does not follow the `<system>@<rom_filename>.fav` convention
    /// or contains unsafe path components.
    InvalidFilename { filename: String },
    /// Marker content is not a single non-empty UTF-8 ROM path.
    InvalidContent { filename: String },
    /// The referenced ROM is not in the local library.
    RomNotFound {
        filename: String,
        system: String,
        rom_filename: String,
    },
    /// The ROM is already favorited (at the root or in a subfolder).
    AlreadyFavorite { filename: String },
}

/// Summary returned after importing a pack of `.fav` markers.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FavoriteImportSummary {
    /// Number of markers written to `_favorites/`.
    pub added: usize,
    /// Markers that were not added, with the reason.
    #[serde(default)]
    pub skipped: Vec<FavoriteImportSkip>,
}

/// Parse a RePlayOS `.fav` marker filename (`<system>@<rom_filename>.fav`).
///
/// The extension is accepted case-insensitively; callers that write the
/// marker should build the canonical lowercase `.fav` name from the returned
/// parts. Names with empty parts, path separators, control characters, `.` /
/// `..` components, or internal (`_` / `.` prefixed) system folders are
/// rejected so an upload can never escape `_favorites/`.
pub fn parse_favorite_marker_filename(filename: &str) -> Option<FavoriteMarkerName> {
    if filename.len() > MAX_FAVORITE_MARKER_FILENAME_BYTES {
        return None;
    }
    let (stem, extension) = filename.rsplit_once('.')?;
    if !extension.eq_ignore_ascii_case("fav") {
        return None;
    }
    let (system, rom_filename) = stem.split_once('@')?;
    if !is_safe_marker_system(system) || !is_safe_marker_rom_filename(rom_filename) {
        return None;
    }
    Some(FavoriteMarkerName {
        system: system.to_string(),
        rom_filename: rom_filename.to_string(),
    })
}

fn is_safe_marker_system(system: &str) -> bool {
    !system.is_empty()
        && !system.starts_with('_')
        && !system.starts_with('.')
        && !has_path_separator_or_control(system)
}

fn is_safe_marker_rom_filename(rom_filename: &str) -> bool {
    !rom_filename.is_empty()
        && rom_filename != "."
        && rom_filename != ".."
        && !has_path_separator_or_control(rom_filename)
}

fn has_path_separator_or_control(value: &str) -> bool {
    value
        .chars()
        .any(|ch| matches!(ch, '/' | '\\') || ch.is_control())
}

/// Check that an uploaded `.fav` file contains a single plain-text ROM path.
///
/// A UTF-8 BOM and surrounding whitespace/line endings are tolerated; empty
/// content, embedded control characters (including extra lines), non-UTF-8
/// bytes, and oversized paths are rejected.
pub fn validate_favorite_marker_content(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let path = text.trim();
    if path.is_empty() || path.len() > MAX_FAVORITE_MARKER_CONTENT_BYTES {
        return false;
    }
    !path.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_conventional_marker_filename() {
        let parsed = parse_favorite_marker_filename("sega_smd@Sonic.md.fav").unwrap();
        assert_eq!(parsed.system, "sega_smd");
        assert_eq!(parsed.rom_filename, "Sonic.md");
    }

    #[test]
    fn keeps_at_signs_in_rom_filename_and_accepts_uppercase_extension() {
        let parsed = parse_favorite_marker_filename("sega_smd@Sonic@2.md.FAV").unwrap();
        assert_eq!(parsed.system, "sega_smd");
        assert_eq!(parsed.rom_filename, "Sonic@2.md");
    }

    #[test]
    fn rejects_malformed_or_unsafe_marker_filenames() {
        for filename in [
            "",
            "sega_smd@Sonic.md",
            "sega_smd@Sonic.md.rec",
            "@Sonic.md.fav",
            "sega_smd@.fav",
            "sega_smd@..fav",
            "no_at_sign.fav",
            "_favorites@Sonic.md.fav",
            ".hidden@Sonic.md.fav",
            "../sega_smd@Sonic.md.fav",
            "sega_smd@sub/Sonic.md.fav",
            "sega_smd@sub\\Sonic.md.fav",
            "sega_smd@Sonic\n.md.fav",
            "sega_smd@Sonic.md.fav.tmp",
        ] {
            assert!(
                parse_favorite_marker_filename(filename).is_none(),
                "expected {filename:?} to be rejected"
            );
        }
    }

    #[test]
    fn rejects_overlong_marker_filename() {
        let filename = format!("sega_smd@{}.fav", "a".repeat(250));
        assert!(parse_favorite_marker_filename(&filename).is_none());
    }

    #[test]
    fn accepts_plain_text_marker_content() {
        assert!(validate_favorite_marker_content(b"sega_smd/Sonic.md"));
        assert!(validate_favorite_marker_content(
            b"/roms/sega_smd/Sonic.md\n"
        ));
        assert!(validate_favorite_marker_content(
            "\u{feff}/roms/sega_smd/Sonic.md\r\n".as_bytes()
        ));
    }

    #[test]
    fn rejects_invalid_marker_content() {
        assert!(!validate_favorite_marker_content(b""));
        assert!(!validate_favorite_marker_content(b"  \n\t "));
        assert!(!validate_favorite_marker_content(b"\xff\xfe\x00binary"));
        assert!(!validate_favorite_marker_content(
            b"sega_smd/Sonic.md\nextra"
        ));
        assert!(!validate_favorite_marker_content(b"sega_smd/Sonic\0.md"));
        assert!(!validate_favorite_marker_content(
            "a".repeat(MAX_FAVORITE_MARKER_CONTENT_BYTES + 1).as_bytes()
        ));
    }
}
