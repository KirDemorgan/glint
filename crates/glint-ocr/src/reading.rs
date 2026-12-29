use glint_capture::Frame;

use crate::codes::{Codes, web_link};
use crate::{Result, recognize};

/// What a capture says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// The text, with the contents of QR codes after it.
    pub text: String,
    /// Whether it is a QR code that was read and nothing else.
    pub is_code: bool,
    /// The web address in the only QR code.
    pub link: Option<String>,
}

/// Reads the QR codes and the text in `image`. When the codes are what it mainly shows, the
/// captions around them are left out.
pub fn read(image: &Frame) -> Result<Reading> {
    let codes = Codes::find(image);
    if codes.are_the_main_thing() {
        return Ok(Reading::of(codes.contents, String::new()));
    }
    match recognize(image) {
        Ok(text) => Ok(Reading::of(codes.contents, text)),
        Err(error) if codes.contents.is_empty() => Err(error),
        Err(error) => {
            tracing::warn!(%error, "only the codes were read");
            Ok(Reading::of(codes.contents, String::new()))
        }
    }
}

impl Reading {
    fn of(codes: Vec<String>, text: String) -> Self {
        let link = match codes.as_slice() {
            [only] => web_link(only).map(str::to_owned),
            _ => None,
        };
        let is_code = text.is_empty() && !codes.is_empty();
        let parts: Vec<String> = std::iter::once(text)
            .chain(codes)
            .filter(|part| !part.is_empty())
            .collect();
        Self {
            text: parts.join("\n"),
            is_code,
            link,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_follow_the_text_and_a_single_link_can_be_opened() {
        let link = "https://example.com".to_owned();
        let both = Reading::of(vec![link.clone()], "Меню".to_owned());
        assert_eq!(both.text, "Меню\nhttps://example.com");
        assert_eq!((both.is_code, both.link), (false, Some(link.clone())));
        let two = Reading::of(vec![link, "b".to_owned()], String::new());
        assert_eq!(two.text, "https://example.com\nb");
        assert_eq!((two.is_code, two.link), (true, None));
        let nothing = Reading::of(Vec::new(), String::new());
        assert_eq!((nothing.text.as_str(), nothing.is_code), ("", false));
    }
}
