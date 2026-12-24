/// One recognized word and where it is in the picture.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Word {
    pub text: String,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

pub(crate) type Line = Vec<Word>;

impl Word {
    fn shares_line_with(&self, other: &Self) -> bool {
        let shared = self.bottom.min(other.bottom) - self.top.max(other.top);
        shared > 0.5 * (self.bottom - self.top).min(other.bottom - other.top)
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.shares_line_with(other) && self.left < other.right && other.left < self.right
    }

    fn holds_center_of(&self, other: &Self) -> bool {
        let center = f32::midpoint(other.left, other.right);
        self.shares_line_with(other) && (self.left..self.right).contains(&center)
    }
}

/// Which alphabet a word read by the native recognizer is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Script {
    /// Has letters no Latin letter looks like.
    Native,
    Latin,
    /// Only letters that look the same in both, as in «СОК» and "COK".
    Lookalike,
    /// Numbers and punctuation.
    Neutral,
}

/// Cyrillic letters that are drawn like Latin ones, and «п», which "n" is often taken for.
const LOOKALIKES: &str = "АВЕЅІЈКМНОРСТУХаеѕіјорсухп";
/// Letters the native recognizer also sees in plain Latin text, as in «Таке» for "Take".
const DOUBTFUL: &str = "гикптз";

fn script(word: &str) -> Script {
    let mut lookalike = false;
    let mut latin = false;
    let mut digit = false;
    for letter in word.chars() {
        if LOOKALIKES.contains(letter) {
            lookalike = true;
        } else if is_latin(letter) {
            latin = true;
        } else if letter.is_alphabetic() {
            return Script::Native;
        } else if letter.is_numeric() {
            digit = true;
        }
    }
    match (latin, lookalike, digit) {
        (true, ..) => Script::Latin,
        (false, true, false) => Script::Lookalike,
        _ => Script::Neutral,
    }
}

/// Whether the word proves that native text is there.
fn is_surely_native(word: &str) -> bool {
    script(word) == Script::Native
        && word.chars().any(|letter| {
            letter.is_alphabetic()
                && !is_latin(letter)
                && !LOOKALIKES.contains(letter)
                && !DOUBTFUL.contains(letter)
        })
}

fn is_latin(letter: char) -> bool {
    letter.is_alphabetic() && letter < '\u{0250}'
}

/// What the words around one tell about its alphabet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Neighbours {
    /// Native text, with fewer Latin words than native ones.
    Native,
    /// Some native text among more Latin words.
    MostlyLatin,
    Latin,
    Unclear,
}

impl Neighbours {
    fn of<'a>(words: impl IntoIterator<Item = &'a Word>) -> Self {
        let (mut native, mut latin, mut proven) = (0, 0, false);
        for word in words {
            match script(&word.text) {
                Script::Native => native += 1,
                Script::Latin => latin += 1,
                Script::Lookalike | Script::Neutral => {}
            }
            proven |= is_surely_native(&word.text);
        }
        if !proven {
            return if latin > 0 {
                Self::Latin
            } else {
                Self::Unclear
            };
        }
        if native >= latin {
            Self::Native
        } else {
            Self::MostlyLatin
        }
    }
}

/// The text of one recognizer.
pub(crate) fn plain(lines: &[Line]) -> String {
    joined(lines.iter().map(|line| {
        line.iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>()
    }))
}

/// Takes words in the native alphabet from the native recognizer and everything else, which it
/// reads poorly, from the Latin one.
pub(crate) fn merge(native: &[Line], latin: &[Line]) -> String {
    let latin: Vec<&Word> = latin.iter().flatten().collect();
    let whole = Neighbours::of(native.iter().flatten());
    joined(native.iter().map(|line| {
        let around = match Neighbours::of(line) {
            Neighbours::Unclear => whole,
            clear => clear,
        };
        line.iter()
            .flat_map(|word| {
                let keep = match script(&word.text) {
                    Script::Native => around != Neighbours::Latin,
                    Script::Lookalike => matches!(around, Neighbours::Native | Neighbours::Unclear),
                    Script::Latin | Script::Neutral => false,
                };
                if keep || !latin.iter().any(|other| word.overlaps(other)) {
                    return vec![word.text.as_str()];
                }
                latin
                    .iter()
                    .filter(|other| word.holds_center_of(other))
                    .map(|other| other.text.as_str())
                    .collect()
            })
            .collect()
    }))
}

fn joined<'a>(lines: impl Iterator<Item = Vec<&'a str>>) -> String {
    lines
        .map(|words| {
            words.iter().fold(String::new(), |mut line, word| {
                if needs_space(&line, word) {
                    line.push(' ');
                }
                line.push_str(word);
                line
            })
        })
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\r\n")
}

/// Chinese and Japanese are written without spaces, yet every character is its own word here.
fn needs_space(line: &str, word: &str) -> bool {
    match (line.chars().next_back(), word.chars().next()) {
        (Some(before), Some(after)) => !(is_ideographic(before) && is_ideographic(after)),
        _ => false,
    }
}

fn is_ideographic(letter: char) -> bool {
    matches!(letter, '\u{3000}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{FF00}'..='\u{FFEF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Words ten units wide per letter, one space apart, on the line at `row`.
    fn line(row: u8, text: &str) -> Line {
        let mut left = 0.0;
        text.split(' ')
            .map(|word| {
                let width = 10.0 * word.chars().map(|_| 1.0).sum::<f32>();
                let top = f32::from(row) * 30.0;
                let placed = Word {
                    text: word.to_owned(),
                    left,
                    top,
                    right: left + width,
                    bottom: top + 20.0,
                };
                left += width + 10.0;
                placed
            })
            .collect()
    }

    fn merged(native: &str, latin: &str) -> String {
        merge(&[line(0, native)], &[line(0, latin)])
    }

    #[test]
    fn each_alphabet_comes_from_the_recognizer_that_knows_it() {
        assert_eq!(
            merged(
                "Скачай GIintSetup.exe и запусти cargo buiId",
                "CKaqaä GlintSetup.exe n 3anycTM cargo build"
            ),
            "Скачай GlintSetup.exe и запусти cargo build"
        );
    }

    #[test]
    fn numbers_come_from_the_latin_recognizer() {
        assert_eq!(
            merged("Цена: 1 250 (-1596)", "ueHa: 1 250 (-15%)"),
            "Цена: 1 250 (-15%)"
        );
        assert_eq!(merged("Версия О.1.О", "BepcMA 0.1.0"), "Версия 0.1.0");
    }

    #[test]
    fn lookalike_words_follow_their_neighbours() {
        assert_eq!(
            merged("Он сказал СОК и ушёл", "OH cKa3an COK M ywen"),
            "Он сказал СОК и ушёл"
        );
        assert_eq!(
            merged("SOCkET СОРУ PAPER", "SOCKET COPY PAPER"),
            "SOCKET COPY PAPER"
        );
        assert_eq!(merged("Ореп settings", "Open settings"), "Open settings");
        assert_eq!(
            merged(
                "Файл на диске Glint GitHub release",
                "Oaiii1 Ha AhCKe Glint GitHub release"
            ),
            "Файл на диске Glint GitHub release"
        );
    }

    #[test]
    fn a_line_without_a_surely_native_letter_is_latin() {
        assert_eq!(
            merged("Таке a screenshot от window", "Take a screenshot or window"),
            "Take a screenshot or window"
        );
        assert_eq!(
            merged("Письмо от GitHub и Google", "nncbM0 OT GitHub M Google"),
            "Письмо от GitHub и Google"
        );
        assert_eq!(
            merged("let total = 42; сумма", "let total = 42; cyMMa"),
            "let total = 42; сумма"
        );
    }

    #[test]
    fn a_lookalike_alone_on_its_line_follows_the_whole_text() {
        let native = [line(0, "Настройки"), line(1, "СОК")];
        let latin = [line(0, "HacTpoVIKM"), line(1, "COK")];
        assert_eq!(merge(&native, &latin), "Настройки\r\nСОК");

        let native = [line(0, "Settings"), line(1, "СОРУ")];
        let latin = [line(0, "Settings"), line(1, "COPY")];
        assert_eq!(merge(&native, &latin), "Settings\r\nCOPY");
    }

    #[test]
    fn differently_split_words_are_neither_lost_nor_doubled() {
        assert_eq!(merged("Glint О. 1 .О", "Glint 0.1.0.0"), "Glint 0.1.0.0");
        assert_eq!(merged("Iettotal = 1", "let total = 1"), "let total = 1");
    }

    #[test]
    fn a_word_only_the_native_recognizer_saw_is_kept() {
        let native = [line(0, "Файл"), line(1, "README")];
        assert_eq!(merge(&native, &[line(0, "4)a")]), "Файл\r\nREADME");
        assert_eq!(merge(&[], &[]), "");
    }

    #[test]
    fn ideographs_are_not_spaced_apart() {
        assert_eq!(
            plain(&[line(0, "設 定 を Glint で 開 く")]),
            "設定を Glint で開く"
        );
        assert_eq!(
            plain(&[line(0, "one two"), line(1, "three")]),
            "one two\r\nthree"
        );
    }
}
