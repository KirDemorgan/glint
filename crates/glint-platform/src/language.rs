use windows::Win32::Globalization::GetUserDefaultUILanguage;

/// Language of the app's own text, following the Windows display language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Russian,
}

impl Language {
    /// The language of the signed-in user's Windows display language, English when Glint has
    /// no translation for it.
    #[must_use]
    pub fn of_user_interface() -> Self {
        // SAFETY: reads a per-user setting; no arguments.
        Self::from_lang_id(unsafe { GetUserDefaultUILanguage() })
    }

    /// Maps a Windows `LANGID`; only its primary language (the low 10 bits) matters.
    #[must_use]
    pub fn from_lang_id(lang_id: u16) -> Self {
        const LANG_RUSSIAN: u16 = 0x19;
        if lang_id & 0x3ff == LANG_RUSSIAN {
            Self::Russian
        } else {
            Self::English
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_russian_locale_maps_to_russian() {
        assert_eq!(Language::from_lang_id(0x0419), Language::Russian);
        assert_eq!(Language::from_lang_id(0x0819), Language::Russian, "ru-MD");
        assert_eq!(Language::from_lang_id(0x0409), Language::English);
        assert_eq!(Language::from_lang_id(0x0422), Language::English, "uk-UA");
    }
}
