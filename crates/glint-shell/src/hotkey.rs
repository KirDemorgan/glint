use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_DELETE, VK_END, VK_F1, VK_HOME, VK_INSERT, VK_NEXT, VK_PAUSE, VK_PRIOR,
    VK_SNAPSHOT, VK_SPACE,
};

/// Modifier keys held together with a hotkey's key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per physical modifier key"
)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

/// A global keyboard shortcut, written like `PrintScreen` or `Ctrl+Shift+S`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Hotkey {
    pub modifiers: Modifiers,
    /// Windows virtual-key code of the main key.
    pub key: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HotkeyError {
    #[error("the shortcut is empty")]
    Empty,
    #[error("unknown key `{0}`")]
    UnknownKey(String),
    #[error("`{0}` is not a modifier; use Ctrl, Alt, Shift or Win")]
    UnknownModifier(String),
    #[error("modifier `{0}` appears twice")]
    RepeatedModifier(String),
}

const NAMED_KEYS: [(&str, VIRTUAL_KEY); 10] = [
    ("PrintScreen", VK_SNAPSHOT),
    ("Space", VK_SPACE),
    ("Insert", VK_INSERT),
    ("Delete", VK_DELETE),
    ("Home", VK_HOME),
    ("End", VK_END),
    ("PageUp", VK_PRIOR),
    ("PageDown", VK_NEXT),
    ("Pause", VK_PAUSE),
    ("PrtSc", VK_SNAPSHOT),
];

impl Hotkey {
    pub const PRINT_SCREEN: Self = Self {
        modifiers: Modifiers {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
        },
        key: VK_SNAPSHOT.0,
    };

    /// Whether pressing `key` while `held` modifiers are down triggers this hotkey. Extra
    /// modifiers do not match, so `Ctrl+Shift+S` stays free while this is `Ctrl+S`.
    #[must_use]
    pub fn matches(&self, key: u16, held: Modifiers) -> bool {
        self.key == key && self.modifiers == held
    }
}

impl FromStr for Hotkey {
    type Err = HotkeyError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let Some((key, modifier_names)) = parts.split_last() else {
            return Err(HotkeyError::Empty);
        };
        if key.is_empty() {
            return Err(HotkeyError::Empty);
        }
        let mut modifiers = Modifiers::default();
        for name in modifier_names {
            let flag = match name.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => &mut modifiers.ctrl,
                "alt" => &mut modifiers.alt,
                "shift" => &mut modifiers.shift,
                "win" | "windows" => &mut modifiers.win,
                _ => return Err(HotkeyError::UnknownModifier((*name).to_owned())),
            };
            if *flag {
                return Err(HotkeyError::RepeatedModifier((*name).to_owned()));
            }
            *flag = true;
        }
        Ok(Self {
            modifiers,
            key: parse_key(key).ok_or_else(|| HotkeyError::UnknownKey((*key).to_owned()))?,
        })
    }
}

fn parse_key(name: &str) -> Option<u16> {
    if let Some((_, key)) = NAMED_KEYS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
    {
        return Some(key.0);
    }
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && c.is_ascii_alphanumeric()
    {
        return Some(u16::from(c.to_ascii_uppercase() as u8));
    }
    let number: u16 = name
        .strip_prefix(['F', 'f'])
        .and_then(|digits| digits.parse().ok())?;
    (1..=24).contains(&number).then(|| VK_F1.0 + number - 1)
}

fn key_name(key: u16) -> String {
    if let Some((name, _)) = NAMED_KEYS.iter().find(|(_, vk)| vk.0 == key) {
        return (*name).to_owned();
    }
    if (VK_F1.0..VK_F1.0 + 24).contains(&key) {
        return format!("F{}", key - VK_F1.0 + 1);
    }
    match u8::try_from(key) {
        Ok(byte) if byte.is_ascii_alphanumeric() => char::from(byte).to_string(),
        _ => format!("0x{key:02X}"),
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Modifiers {
            ctrl,
            alt,
            shift,
            win,
        } = self.modifiers;
        for (held, name) in [(win, "Win"), (ctrl, "Ctrl"), (alt, "Alt"), (shift, "Shift")] {
            if held {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&key_name(self.key))
    }
}

impl TryFrom<String> for Hotkey {
    type Error = HotkeyError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<Hotkey> for String {
    fn from(hotkey: Hotkey) -> Self {
        hotkey.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hotkey(text: &str) -> Hotkey {
        text.parse().unwrap()
    }

    #[test]
    fn parses_named_keys_letters_digits_and_function_keys() {
        assert_eq!(hotkey("PrintScreen"), Hotkey::PRINT_SCREEN);
        assert_eq!(hotkey("prtsc"), Hotkey::PRINT_SCREEN);
        assert_eq!(hotkey("Ctrl+Shift+s").key, u16::from(b'S'));
        assert_eq!(hotkey("Alt+4").key, u16::from(b'4'));
        assert_eq!(hotkey("F12").key, VK_F1.0 + 11);
        assert_eq!(hotkey("Shift+PageDown").key, VK_NEXT.0);
    }

    #[test]
    fn parses_modifiers_in_any_case_and_order_with_spaces() {
        let parsed = hotkey(" shift + WIN + s ");
        assert_eq!(
            parsed.modifiers,
            Modifiers {
                shift: true,
                win: true,
                ..Modifiers::default()
            }
        );
        assert!(hotkey("Control+Alt+Delete").modifiers.ctrl);
    }

    #[test]
    fn rejects_malformed_shortcuts() {
        assert_eq!("".parse::<Hotkey>(), Err(HotkeyError::Empty));
        assert_eq!("Ctrl+".parse::<Hotkey>(), Err(HotkeyError::Empty));
        assert_eq!(
            "Ctrl+Banana".parse::<Hotkey>(),
            Err(HotkeyError::UnknownKey("Banana".into()))
        );
        assert_eq!(
            "Hyper+S".parse::<Hotkey>(),
            Err(HotkeyError::UnknownModifier("Hyper".into()))
        );
        assert_eq!(
            "Ctrl+ctrl+S".parse::<Hotkey>(),
            Err(HotkeyError::RepeatedModifier("ctrl".into()))
        );
        assert!("F25".parse::<Hotkey>().is_err());
        assert!("F0".parse::<Hotkey>().is_err());
    }

    #[test]
    fn displays_in_a_canonical_order_and_round_trips() {
        for text in [
            "PrintScreen",
            "Win+Shift+S",
            "Ctrl+Alt+F5",
            "Ctrl+1",
            "Space",
        ] {
            assert_eq!(hotkey(text).to_string(), text);
        }
        assert_eq!(hotkey("shift+ctrl+s").to_string(), "Ctrl+Shift+S");
        let odd = Hotkey {
            modifiers: Modifiers::default(),
            key: 0xBA,
        };
        assert_eq!(odd.to_string(), "0xBA");
    }

    #[test]
    fn matching_requires_exactly_the_same_modifiers() {
        let save = hotkey("Ctrl+S");
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        assert!(save.matches(u16::from(b'S'), ctrl));
        assert!(!save.matches(u16::from(b'S'), Modifiers::default()));
        assert!(!save.matches(
            u16::from(b'S'),
            Modifiers {
                shift: true,
                ..ctrl
            }
        ));
        assert!(!save.matches(u16::from(b'A'), ctrl));
    }

    #[test]
    fn serializes_as_its_text() {
        let json = serde_json::to_string(&hotkey("Win+Shift+S")).unwrap();
        assert_eq!(json, "\"Win+Shift+S\"");
        assert_eq!(
            serde_json::from_str::<Hotkey>(&json).unwrap(),
            hotkey("Win+Shift+S")
        );
        assert!(serde_json::from_str::<Hotkey>("\"Ctrl+Nope\"").is_err());
    }
}
