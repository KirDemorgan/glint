use glint_platform::Language;
use glint_shell::{Hotkey, MenuEntry};

/// What a tray menu item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Capture = 1,
    OpenFolder,
    ToggleAutostart,
    Quit,
}

impl Command {
    const ALL: [Self; 4] = [
        Self::Capture,
        Self::OpenFolder,
        Self::ToggleAutostart,
        Self::Quit,
    ];

    pub fn from_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|command| *command as u32 == id)
    }
}

/// Every piece of text the app shows outside the overlay.
#[derive(Debug)]
pub struct ShellText {
    pub capture: &'static str,
    pub open_folder: &'static str,
    pub autostart: &'static str,
    pub quit: &'static str,
    pub tooltip_suffix: &'static str,
    pub hotkey_failed_title: &'static str,
    pub text_copied: &'static str,
    pub no_text: &'static str,
    pub no_text_hint: &'static str,
    pub text_failed: &'static str,
    pub no_text_language: &'static str,
}

impl ShellText {
    pub const ENGLISH: Self = Self {
        capture: "Take screenshot",
        open_folder: "Open screenshots folder",
        autostart: "Start with Windows",
        quit: "Quit Glint",
        tooltip_suffix: "to take a screenshot",
        hotkey_failed_title: "The screenshot shortcut is not available",
        text_copied: "Text copied",
        no_text: "No text found",
        no_text_hint: "Try selecting a larger area around it",
        text_failed: "The text could not be read",
        no_text_language: "Add a language with text recognition in Settings › Time & language",
    };

    pub const RUSSIAN: Self = Self {
        capture: "Сделать снимок",
        open_folder: "Открыть папку снимков",
        autostart: "Запускать вместе с Windows",
        quit: "Выйти из Glint",
        tooltip_suffix: "— сделать снимок",
        hotkey_failed_title: "Клавиша снимка недоступна",
        text_copied: "Текст скопирован",
        no_text: "Текст не найден",
        no_text_hint: "Попробуйте выделить область побольше",
        text_failed: "Не удалось прочитать текст",
        no_text_language: "Добавьте язык с распознаванием текста: Параметры › Время и язык",
    };

    pub fn for_language(language: Language) -> &'static Self {
        match language {
            Language::English => &Self::ENGLISH,
            Language::Russian => &Self::RUSSIAN,
        }
    }

    pub fn tooltip(&self, hotkey: Hotkey) -> String {
        format!("Glint · {hotkey} {}", self.tooltip_suffix)
    }

    pub fn menu(&self, hotkey: Hotkey, autostart: bool) -> Vec<MenuEntry> {
        let item = |command: Command, label: String, checked: bool| MenuEntry::Item {
            id: command as u32,
            label,
            checked,
        };
        vec![
            item(
                Command::Capture,
                format!("{}\t{hotkey}", self.capture),
                false,
            ),
            item(Command::OpenFolder, self.open_folder.to_owned(), false),
            MenuEntry::Separator,
            item(
                Command::ToggleAutostart,
                self.autostart.to_owned(),
                autostart,
            ),
            MenuEntry::Separator,
            item(Command::Quit, self.quit.to_owned(), false),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_map_back_to_commands() {
        for command in Command::ALL {
            assert_eq!(Command::from_id(command as u32), Some(command));
        }
        assert_eq!(Command::from_id(0), None);
        assert_eq!(Command::from_id(99), None);
    }

    #[test]
    fn menu_shows_the_hotkey_and_the_autostart_state() {
        let hotkey = "Ctrl+Shift+S".parse().unwrap();
        let menu = ShellText::RUSSIAN.menu(hotkey, true);
        assert_eq!(
            menu[0],
            MenuEntry::Item {
                id: Command::Capture as u32,
                label: "Сделать снимок\tCtrl+Shift+S".into(),
                checked: false,
            }
        );
        assert!(matches!(
            &menu[3],
            MenuEntry::Item { id, checked: true, .. } if *id == Command::ToggleAutostart as u32
        ));
        assert_eq!(
            menu.iter().filter(|e| **e == MenuEntry::Separator).count(),
            2
        );
        let off = ShellText::ENGLISH.menu(hotkey, false);
        assert!(matches!(&off[3], MenuEntry::Item { checked: false, .. }));
    }

    #[test]
    fn texts_follow_the_language_and_name_the_hotkey() {
        let text = ShellText::for_language(Language::English);
        assert_eq!(
            text.tooltip(Hotkey::PRINT_SCREEN),
            "Glint · PrintScreen to take a screenshot"
        );
        assert_eq!(
            ShellText::for_language(Language::Russian).tooltip(Hotkey::PRINT_SCREEN),
            "Glint · PrintScreen — сделать снимок"
        );
        for text in [&ShellText::ENGLISH, &ShellText::RUSSIAN] {
            assert!(
                text.tooltip("Win+Shift+PageDown".parse().unwrap())
                    .encode_utf16()
                    .count()
                    < 128
            );
        }
    }
}
