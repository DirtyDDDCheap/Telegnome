//! Marked-up text to Telegram's entities: `**bold**`, `__italic__`, `~~struck~~`,
//! `||hidden||`, `` `code` ``, fenced blocks, `[words](link)` and `> quotes`. Hashtags,
//! mentions, links and commands are found by themselves.

use crate::*;

const MARKS: [&str; 5] = ["**", "__", "~~", "||", "++"];

fn kind_of(mark: &str) -> TextEntityType {
    match mark {
        "**" => TextEntityType::Bold,
        "__" => TextEntityType::Italic,
        "~~" => TextEntityType::Strikethrough,
        "||" => TextEntityType::Spoiler,
        _ => TextEntityType::Underline,
    }
}

/// Telegram counts in UTF-16.
pub(crate) fn length(text: &str) -> i32 {
    text.encode_utf16().count() as i32
}

#[derive(Default)]
struct Writer {
    text: String,
    entities: Vec<t::TextEntity>,
    open: Vec<(&'static str, i32)>,
}

impl Writer {
    fn add(&mut self, from: i32, r#type: TextEntityType) {
        let length = length(&self.text) - from;
        if length > 0 {
            self.entities.push(t::TextEntity {
                offset: from,
                length,
                r#type,
            });
        }
    }

    fn write(&mut self, text: &str, r#type: TextEntityType) {
        let from = length(&self.text);
        self.text.push_str(text);
        self.add(from, r#type);
    }

    fn line(&mut self, mut rest: &str) {
        while let Some(first) = rest.chars().next() {
            if let Some(mark) = MARKS.into_iter().find(|mark| rest.starts_with(mark)) {
                match self.open.iter().position(|(open, _)| *open == mark) {
                    Some(at) => {
                        let (_, from) = self.open.remove(at);
                        self.add(from, kind_of(mark));
                    }
                    None => self.open.push((mark, length(&self.text))),
                }
                rest = &rest[mark.len()..];
                continue;
            }
            if let Some((code, after)) = rest.strip_prefix('`').and_then(|it| it.split_once('`')) {
                self.write(code, TextEntityType::Code);
                rest = after;
                continue;
            }
            if let Some((words, after)) = rest.strip_prefix('[').and_then(|it| it.split_once("]("))
                && let Some((url, after)) = after.split_once(')')
            {
                let url = url.to_owned();
                self.write(
                    words,
                    TextEntityType::TextUrl(t::TextEntityTypeTextUrl { url }),
                );
                rest = after;
                continue;
            }
            self.text.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }

    /// Words that are something by themselves.
    fn find_words(&mut self) {
        let text = self.text.clone();
        let mut offset = 0;
        for word in text.split_inclusive(char::is_whitespace) {
            let from = offset;
            offset += length(word);
            let word = word
                .trim_end()
                .trim_end_matches(['.', ',', '!', '?', ')', ':']);
            let is_taken = self.entities.iter().any(|it| {
                matches!(
                    it.r#type,
                    TextEntityType::Code
                        | TextEntityType::Pre
                        | TextEntityType::PreCode(_)
                        | TextEntityType::TextUrl(_)
                ) && it.offset < from + length(word)
                    && from < it.offset + it.length
            });
            let is_name = word.chars().nth(1).is_some_and(char::is_alphabetic);
            let r#type = match word.chars().next() {
                Some('#') if is_name => TextEntityType::Hashtag,
                Some('@') if is_name => TextEntityType::Mention,
                Some('/') if is_name => TextEntityType::BotCommand,
                _ if word.starts_with("https://") => TextEntityType::Url,
                _ => continue,
            };
            if !is_taken {
                self.entities.push(t::TextEntity {
                    offset: from,
                    length: length(word),
                    r#type,
                });
            }
        }
    }
}

pub(crate) fn mark(source: &str) -> t::FormattedText {
    let mut writer = Writer::default();
    let mut quote: Option<i32> = None;
    let mut lines = source.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some(language) = line.strip_prefix("```") {
            let code: Vec<&str> = lines.by_ref().take_while(|line| *line != "```").collect();
            let r#type = match language {
                "" => TextEntityType::Pre,
                language => TextEntityType::PreCode(t::TextEntityTypePreCode {
                    language: language.to_owned(),
                }),
            };
            writer.write(&code.join("\n"), r#type);
        } else if let Some(quoted) = line.strip_prefix("> ") {
            quote.get_or_insert(length(&writer.text));
            writer.line(quoted);
            if !lines.peek().is_some_and(|next| next.starts_with("> "))
                && let Some(from) = quote.take()
            {
                let is_long = length(&writer.text) - from > 260;
                writer.add(
                    from,
                    if is_long {
                        TextEntityType::ExpandableBlockQuote
                    } else {
                        TextEntityType::BlockQuote
                    },
                );
            }
        } else {
            writer.line(line);
        }
        if lines.peek().is_some() {
            writer.text.push('\n');
        }
    }
    writer.find_words();
    writer
        .entities
        .sort_by_key(|entity| (entity.offset, -entity.length));
    t::FormattedText {
        text: writer.text,
        entities: writer.entities,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_become_entities() {
        let text = mark("🏔 **гори** і `код`, #ліс\n> цитата\nkінець");
        assert_eq!(text.text, "🏔 гори і код, #ліс\nцитата\nkінець");
        let found: Vec<_> = text
            .entities
            .iter()
            .map(|it| (it.offset, it.length, it.r#type.clone()))
            .collect();
        assert_eq!(
            found,
            [
                (3, 4, TextEntityType::Bold),
                (10, 3, TextEntityType::Code),
                (15, 4, TextEntityType::Hashtag),
                (20, 6, TextEntityType::BlockQuote),
            ]
        );
    }

    #[test]
    fn a_fence_keeps_its_marks() {
        let text = mark("```rust\nlet a = **b;\n```\nпісля");
        assert_eq!(text.text, "let a = **b;\nпісля");
        assert_eq!(text.entities.len(), 1);
    }
}
