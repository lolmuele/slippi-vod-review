//! Key chords ("Ctrl+Shift+Z"): parsing, the stored form, and the label shown in the UI.

use eframe::egui::Key;

/// Modifier keys held with a key. `ctrl` is the platform's command key (Ctrl on Linux and
/// Windows, Cmd on macOS).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Mods {
    pub const NONE: Self = Self {
        ctrl: false,
        shift: false,
        alt: false,
    };

    pub fn from_egui(m: eframe::egui::Modifiers) -> Self {
        Self {
            ctrl: m.command,
            shift: m.shift,
            alt: m.alt,
        }
    }
}

/// One key plus the modifiers that must be held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyChord {
    pub mods: Mods,
    pub key: Key,
}

/// Why a stored chord couldn't be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChordError {
    Empty,
    UnknownKey(String),
    UnknownModifier(String),
}

impl std::fmt::Display for ChordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "no key given"),
            Self::UnknownKey(k) => write!(f, "unknown key \"{k}\""),
            Self::UnknownModifier(m) => write!(f, "unknown modifier \"{m}\""),
        }
    }
}

impl KeyChord {
    pub const fn new(key: Key) -> Self {
        Self {
            mods: Mods::NONE,
            key,
        }
    }

    pub const fn shift(key: Key) -> Self {
        Self {
            mods: Mods {
                ctrl: false,
                shift: true,
                alt: false,
            },
            key,
        }
    }

    pub const fn ctrl(key: Key) -> Self {
        Self {
            mods: Mods {
                ctrl: true,
                shift: false,
                alt: false,
            },
            key,
        }
    }

    pub const fn ctrl_shift(key: Key) -> Self {
        Self {
            mods: Mods {
                ctrl: true,
                shift: true,
                alt: false,
            },
            key,
        }
    }

    /// Parse the stored form: modifiers then the key, joined by `+` (`"Ctrl+Shift+Z"`,
    /// `"Shift+ArrowLeft"`, `"["`, `"Ctrl++"`). Modifier names ignore case; `Cmd` means `Ctrl`.
    /// Keys use egui's names or symbols, and single letters may be lower case.
    pub fn parse(s: &str) -> Result<Self, ChordError> {
        let s = s.trim();
        if s.is_empty() {
            return Err(ChordError::Empty);
        }
        // The key is whatever follows the last `+` that separates parts. A chord ending in
        // `+` binds the `+` key itself ("+" alone, or "Ctrl++").
        let (mods_part, key_part) = if s == "+" {
            ("", "+")
        } else if let Some(m) = s.strip_suffix("++") {
            (m, "+")
        } else {
            match s.rsplit_once('+') {
                Some((m, k)) => (m, k),
                None => ("", s),
            }
        };
        let mut mods = Mods::NONE;
        for m in mods_part.split('+').map(str::trim).filter(|m| !m.is_empty()) {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "command" => mods.ctrl = true,
                "shift" => mods.shift = true,
                "alt" | "option" => mods.alt = true,
                _ => return Err(ChordError::UnknownModifier(m.to_string())),
            }
        }
        let key_part = key_part.trim();
        if key_part.is_empty() {
            return Err(ChordError::Empty);
        }
        let key = Key::from_name(key_part)
            .or_else(|| Key::from_name(&key_part.to_ascii_uppercase()))
            .ok_or_else(|| ChordError::UnknownKey(key_part.to_string()))?;
        Ok(Self { mods, key })
    }

    /// The stored form; [`KeyChord::parse`] reads it back.
    pub fn to_setting(self) -> String {
        let mut s = self.modifier_prefix();
        s += self.key.name();
        s
    }

    /// What the UI shows: `"Shift+←"`, `"Ctrl+Z"`, `"Space"`, `"["`.
    pub fn label(self) -> String {
        let mut s = self.modifier_prefix();
        s += key_label(self.key);
        s
    }

    fn modifier_prefix(self) -> String {
        let mut s = String::new();
        if self.mods.ctrl {
            s += if cfg!(target_os = "macos") {
                "Cmd+"
            } else {
                "Ctrl+"
            };
        }
        if self.mods.alt {
            s += "Alt+";
        }
        if self.mods.shift {
            s += "Shift+";
        }
        s
    }
}

/// A short name for a key in the UI.
pub fn key_label(key: Key) -> &'static str {
    match key {
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        Key::ArrowUp => "↑",
        Key::ArrowDown => "↓",
        Key::Escape => "Esc",
        Key::Delete => "Delete",
        Key::Minus => "-",
        _ => key.symbol_or_name(),
    }
}

/// Keys that some keyboard layouts can only type with Shift (punctuation, and digits on
/// AZERTY). A binding for one of them also fires when Shift is held, unless Shift plus that
/// key is bound to something else.
pub fn shift_may_be_layout(key: Key) -> bool {
    use Key::*;
    matches!(
        key,
        Colon
            | Comma
            | Backslash
            | Slash
            | Pipe
            | Questionmark
            | Exclamationmark
            | OpenBracket
            | CloseBracket
            | OpenCurlyBracket
            | CloseCurlyBracket
            | Backtick
            | Minus
            | Period
            | Plus
            | Equals
            | Semicolon
            | Quote
            | Num0
            | Num1
            | Num2
            | Num3
            | Num4
            | Num5
            | Num6
            | Num7
            | Num8
            | Num9
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modifiers_and_keys() {
        assert_eq!(KeyChord::parse("Space"), Ok(KeyChord::new(Key::Space)));
        assert_eq!(KeyChord::parse("Ctrl+Shift+Z"), Ok(KeyChord::ctrl_shift(Key::Z)));
        assert_eq!(
            KeyChord::parse("shift + ArrowLeft"),
            Ok(KeyChord::shift(Key::ArrowLeft))
        );
        assert_eq!(KeyChord::parse("cmd+s"), Ok(KeyChord::ctrl(Key::S)));
        assert_eq!(KeyChord::parse("["), Ok(KeyChord::new(Key::OpenBracket)));
        assert_eq!(KeyChord::parse("\\"), Ok(KeyChord::new(Key::Backslash)));
        assert_eq!(KeyChord::parse("?"), Ok(KeyChord::new(Key::Questionmark)));
        assert_eq!(KeyChord::parse("+"), Ok(KeyChord::new(Key::Plus)));
        assert_eq!(KeyChord::parse("Ctrl++"), Ok(KeyChord::ctrl(Key::Plus)));
        assert_eq!(
            KeyChord::parse("Alt+1"),
            Ok(KeyChord {
                mods: Mods {
                    alt: true,
                    ..Mods::NONE
                },
                key: Key::Num1
            })
        );
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(KeyChord::parse("  "), Err(ChordError::Empty));
        assert_eq!(KeyChord::parse("Ctrl+"), Err(ChordError::Empty));
        assert_eq!(
            KeyChord::parse("Hyper+A"),
            Err(ChordError::UnknownModifier("Hyper".into()))
        );
        assert_eq!(
            KeyChord::parse("Shift+Banana"),
            Err(ChordError::UnknownKey("Banana".into()))
        );
    }

    #[test]
    fn every_key_round_trips_through_the_stored_form() {
        for &key in Key::ALL {
            for mods in [
                Mods::NONE,
                Mods {
                    ctrl: true,
                    shift: true,
                    alt: true,
                },
            ] {
                let chord = KeyChord { mods, key };
                assert_eq!(KeyChord::parse(&chord.to_setting()), Ok(chord), "{key:?}");
            }
        }
    }

    #[test]
    fn labels_are_short() {
        assert_eq!(KeyChord::shift(Key::ArrowLeft).label(), "Shift+←");
        assert_eq!(KeyChord::new(Key::CloseBracket).label(), "]");
        assert_eq!(KeyChord::new(Key::Escape).label(), "Esc");
        if !cfg!(target_os = "macos") {
            assert_eq!(KeyChord::ctrl_shift(Key::Z).label(), "Ctrl+Shift+Z");
        }
    }
}
