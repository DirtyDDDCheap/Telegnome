//! An article as the lines of the editor, and as the blocks that Telegram sends and shows.

use tdlib_rs::enums::{InputFile, InputPageBlock, PageBlock, RichText};
use tdlib_rs::types::{self, File, InputFileId, InputFileLocal, PageBlockListItem, RichTextPlain};

/// Nested lists go this deep.
pub const MAX_LEVEL: i32 = 5;
/// A line break inside a paragraph; "\n" ends one.
pub const SOFT_BREAK: char = '\u{2028}';

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Bullet,
    Number,
    Check(bool),
}

/// What a line is.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Body,
    /// From 1, the largest, to 6.
    Heading(i32),
    Item {
        mark: Mark,
        level: i32,
    },
    Quote {
        /// Shows only its start until it is opened.
        is_folded: bool,
    },
    PullQuote,
    Code {
        language: String,
    },
    Footer,
}

#[derive(Clone, Debug, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "there are never many")]
pub enum Line {
    /// Quotes and code of several lines are several of these.
    Text(Kind, RichText),
    /// A picture, table or formula, or anything else that isn't edited as text.
    Object(PageBlock),
}

pub fn plain(text: impl Into<String>) -> RichText {
    RichText::Plain(RichTextPlain { text: text.into() })
}

/// The numbers of the lines that are items of a numbered list.
pub fn numbers<'a>(kinds: impl Iterator<Item = Option<&'a Kind>>) -> Vec<i32> {
    let mut counts: Vec<i32> = Vec::new();
    kinds
        .map(|kind| {
            let Some(Kind::Item { mark, level }) = kind else {
                counts.clear();
                return 0;
            };
            let level = *level as usize;
            counts.resize(level + 1, 0);
            counts[level] = match mark {
                Mark::Number => counts[level] + 1,
                _ => 0,
            };
            counts[level]
        })
        .collect()
}

pub fn lines_of(blocks: &[PageBlock]) -> Vec<Line> {
    let mut lines = Vec::new();
    for block in blocks {
        if !add_lines(block, &mut lines) {
            lines.push(Line::Object(block.clone()));
        }
    }
    lines
}

/// Whether the block can be edited as text without losing anything.
fn add_lines(block: &PageBlock, lines: &mut Vec<Line>) -> bool {
    let line = |kind: Kind, text: &RichText| Line::Text(kind, text.clone());
    match block {
        PageBlock::Paragraph(block) => lines.push(line(Kind::Body, &block.text)),
        PageBlock::SectionHeading(block) => {
            lines.push(line(Kind::Heading(block.size.clamp(1, 6)), &block.text));
        }
        PageBlock::Footer(block) => lines.push(line(Kind::Footer, &block.footer)),
        PageBlock::Preformatted(block) => {
            let language = block.language.clone();
            lines.push(line(Kind::Code { language }, &block.text));
        }
        PageBlock::PullQuote(block) if block.credit.is_none() => {
            lines.push(line(Kind::PullQuote, &block.text));
        }
        PageBlock::BlockQuote(block) if block.credit.is_none() => {
            return add_quote(&block.blocks, false, lines);
        }
        PageBlock::ExpandableBlockQuote(block) if block.credit.is_none() => {
            return add_quote(&block.blocks, true, lines);
        }
        PageBlock::List(block) => {
            let mut items = Vec::new();
            if !add_items(&block.items, 0, &mut items) {
                return false;
            }
            lines.append(&mut items);
        }
        _ => return false,
    }
    true
}

fn add_quote(blocks: &[PageBlock], is_folded: bool, lines: &mut Vec<Line>) -> bool {
    let texts: Option<Vec<_>> = blocks
        .iter()
        .map(|block| match block {
            PageBlock::Paragraph(block) => Some(block.text.clone()),
            _ => None,
        })
        .collect();
    let Some(texts) = texts.filter(|texts| !texts.is_empty()) else {
        return false;
    };
    let quote = |text| Line::Text(Kind::Quote { is_folded }, text);
    lines.extend(texts.into_iter().map(quote));
    true
}

fn add_items(items: &[PageBlockListItem], level: i32, lines: &mut Vec<Line>) -> bool {
    let mut number = 0;
    items.iter().all(|item| {
        let mark = match (item.has_checkbox, item.value) {
            (true, 0) => Mark::Check(item.is_checked),
            (false, 0) => Mark::Bullet,
            (false, _) => Mark::Number,
            _ => return false,
        };
        // The editor counts from one, in digits.
        number = if mark == Mark::Number { number + 1 } else { 0 };
        if item.value != number || !matches!(item.r#type.as_str(), "" | "1") || level > MAX_LEVEL {
            return false;
        }

        let (text, rest) = match item.blocks.split_first() {
            None => (plain(""), &[][..]),
            Some((PageBlock::Paragraph(first), rest)) => (first.text.clone(), rest),
            Some(_) => return false,
        };
        lines.push(Line::Text(Kind::Item { mark, level }, text));
        match rest {
            [] => true,
            [PageBlock::List(inner)] => add_items(&inner.items, level + 1, lines),
            _ => false,
        }
    })
}

pub fn blocks_of(lines: &[Line]) -> Vec<PageBlock> {
    let numbers = numbers(lines.iter().map(|line| match line {
        Line::Text(kind, _) => Some(kind),
        Line::Object(_) => None,
    }));
    let mut blocks = Vec::new();
    let mut at = 0;
    while let Some(line) = lines.get(at) {
        let (kind, text) = match line {
            Line::Text(kind, text) => (kind, text),
            Line::Object(block) => {
                blocks.push(block.clone());
                at += 1;
                continue;
            }
        };
        match kind {
            Kind::Body => {
                if !is_blank(text) {
                    blocks.push(paragraph(text.clone()));
                }
            }
            Kind::Heading(size) if !is_blank(text) => {
                blocks.push(PageBlock::SectionHeading(types::PageBlockSectionHeading {
                    text: text.clone(),
                    size: *size,
                }));
            }
            Kind::Footer if !is_blank(text) => {
                blocks.push(PageBlock::Footer(types::PageBlockFooter {
                    footer: text.clone(),
                }));
            }
            Kind::Heading(_) | Kind::Footer => {}
            Kind::Item { level, .. } => {
                let items = list(lines, &numbers, &mut at, *level);
                blocks.push(PageBlock::List(types::PageBlockList { items }));
                continue;
            }
            Kind::Quote { .. } | Kind::PullQuote | Kind::Code { .. } => {
                let texts = same_kind(&lines[at..], kind);
                at += texts.len();
                if !texts.iter().all(is_blank) {
                    blocks.push(joined(kind, texts));
                }
                continue;
            }
        }
        at += 1;
    }
    blocks
}

/// The texts of the first lines, as long as they are of this kind.
fn same_kind(lines: &[Line], kind: &Kind) -> Vec<RichText> {
    let texts = lines.iter().map_while(|line| match line {
        Line::Text(other, text) if other == kind => Some(text.clone()),
        _ => None,
    });
    texts.collect()
}

fn joined(kind: &Kind, texts: Vec<RichText>) -> PageBlock {
    match kind {
        Kind::Quote { is_folded } => {
            let filled = texts.into_iter().filter(|text| !is_blank(text));
            let blocks = filled.map(paragraph).collect();
            if *is_folded {
                PageBlock::ExpandableBlockQuote(types::PageBlockExpandableBlockQuote {
                    blocks,
                    credit: None,
                })
            } else {
                PageBlock::BlockQuote(types::PageBlockBlockQuote {
                    blocks,
                    credit: None,
                })
            }
        }
        Kind::Code { language } => PageBlock::Preformatted(types::PageBlockPreformatted {
            text: with_breaks(texts),
            language: language.clone(),
        }),
        _ => PageBlock::PullQuote(types::PageBlockPullQuote {
            text: with_breaks(texts),
            credit: None,
        }),
    }
}

fn with_breaks(texts: Vec<RichText>) -> RichText {
    let mut all = Vec::new();
    for text in texts {
        if !all.is_empty() {
            all.push(plain("\n"));
        }
        all.push(text);
    }
    several(all)
}

pub fn several(mut texts: Vec<RichText>) -> RichText {
    match texts.len() {
        0 => plain(""),
        1 => texts.remove(0),
        _ => RichText::RichTexts(types::RichTexts { texts }),
    }
}

fn list(lines: &[Line], numbers: &[i32], at: &mut usize, level: i32) -> Vec<PageBlockListItem> {
    let mut items: Vec<PageBlockListItem> = Vec::new();
    while let Some(Line::Text(Kind::Item { mark, level: own }, text)) = lines.get(*at) {
        if *own < level {
            break;
        }
        if *own > level
            && let Some(parent) = items.last_mut()
        {
            let items = list(lines, numbers, at, *own);
            parent
                .blocks
                .push(PageBlock::List(types::PageBlockList { items }));
            continue;
        }
        let value = numbers[*at];
        let is_numbered = *mark == Mark::Number;
        items.push(PageBlockListItem {
            label: if is_numbered {
                format!("{value}.")
            } else {
                String::new()
            },
            blocks: vec![paragraph(text.clone())],
            has_checkbox: matches!(mark, Mark::Check(_)),
            is_checked: *mark == Mark::Check(true),
            value,
            r#type: if is_numbered {
                "1".to_owned()
            } else {
                String::new()
            },
        });
        *at += 1;
    }
    items
}

pub fn paragraph(text: RichText) -> PageBlock {
    PageBlock::Paragraph(types::PageBlockParagraph { text })
}

pub fn is_blank(text: &RichText) -> bool {
    match text {
        RichText::Plain(plain) => plain.text.trim().is_empty(),
        RichText::RichTexts(several) => several.texts.iter().all(is_blank),
        _ => false,
    }
}

/// Without Telegram Premium only what a normal message can hold may be sent.
pub fn needs_premium(blocks: &[PageBlock]) -> bool {
    blocks.iter().any(|block| match block {
        PageBlock::Paragraph(block) => has_rich_style(&block.text),
        PageBlock::Preformatted(block) => has_rich_style(&block.text),
        PageBlock::BlockQuote(block) => block.credit.is_some() || needs_premium(&block.blocks),
        PageBlock::ExpandableBlockQuote(block) => {
            block.credit.is_some() || needs_premium(&block.blocks)
        }
        _ => true,
    })
}

fn has_rich_style(text: &RichText) -> bool {
    match text {
        RichText::Plain(_) | RichText::CustomEmoji(_) => false,
        RichText::RichTexts(several) => several.texts.iter().any(has_rich_style),
        RichText::Bold(inner) => has_rich_style(&inner.text),
        RichText::Italic(inner) => has_rich_style(&inner.text),
        RichText::Underline(inner) => has_rich_style(&inner.text),
        RichText::Strikethrough(inner) => has_rich_style(&inner.text),
        RichText::Spoiler(inner) => has_rich_style(&inner.text),
        RichText::Fixed(inner) => has_rich_style(&inner.text),
        RichText::Url(inner) => has_rich_style(&inner.text),
        RichText::MentionName(inner) => has_rich_style(&inner.text),
        _ => true,
    }
}

/// `None` for a block that can't be sent, such as one from a newer Telegram.
pub fn to_input(block: &PageBlock) -> Option<InputPageBlock> {
    use InputPageBlock as Input;
    use PageBlock as Block;
    let inner = |blocks: &[PageBlock]| blocks.iter().map(to_input).collect::<Option<Vec<_>>>();
    Some(match block {
        Block::SectionHeading(block) => {
            Input::SectionHeading(types::InputPageBlockSectionHeading {
                text: block.text.clone(),
                size: block.size,
            })
        }
        Block::Paragraph(block) => Input::Paragraph(types::InputPageBlockParagraph {
            text: block.text.clone(),
        }),
        Block::Preformatted(block) => Input::Preformatted(types::InputPageBlockPreformatted {
            text: block.text.clone(),
            language: block.language.clone(),
        }),
        Block::Footer(block) => Input::Footer(types::InputPageBlockFooter {
            footer: block.footer.clone(),
        }),
        Block::Divider => Input::Divider,
        Block::MathematicalExpression(block) => {
            Input::MathematicalExpression(types::InputPageBlockMathematicalExpression {
                expression: block.expression.clone(),
            })
        }
        Block::Anchor(block) => Input::Anchor(types::InputPageBlockAnchor {
            name: block.name.clone(),
        }),
        Block::List(block) => {
            let items = block.items.iter().map(|item| {
                Some(types::InputPageBlockListItem {
                    blocks: inner(&item.blocks)?,
                    has_checkbox: item.has_checkbox,
                    is_checked: item.is_checked,
                    value: item.value,
                    r#type: item.r#type.clone(),
                })
            });
            Input::List(types::InputPageBlockList {
                items: items.collect::<Option<_>>()?,
            })
        }
        Block::BlockQuote(block) => Input::BlockQuote(types::InputPageBlockBlockQuote {
            blocks: inner(&block.blocks)?,
            credit: block.credit.clone(),
        }),
        Block::ExpandableBlockQuote(block) => {
            Input::ExpandableBlockQuote(types::InputPageBlockExpandableBlockQuote {
                blocks: inner(&block.blocks)?,
                credit: block.credit.clone(),
            })
        }
        Block::PullQuote(block) => Input::PullQuote(types::InputPageBlockPullQuote {
            text: block.text.clone(),
            credit: block.credit.clone(),
        }),
        Block::Photo(block) => {
            let photo = block.photo.as_ref()?.sizes.last()?;
            Input::Photo(types::InputPageBlockPhoto {
                photo: types::InputPhoto {
                    photo: input_file(&photo.photo),
                    thumbnail: None,
                    video: None,
                    added_sticker_file_ids: Vec::new(),
                    width: photo.width,
                    height: photo.height,
                },
                caption: block.caption.clone(),
                has_spoiler: block.has_spoiler,
            })
        }
        Block::Video(block) => {
            let video = block.video.as_ref()?;
            Input::Video(types::InputPageBlockVideo {
                video: types::InputVideo {
                    video: input_file(&video.video),
                    thumbnail: None,
                    cover: None,
                    start_timestamp: 0,
                    added_sticker_file_ids: Vec::new(),
                    duration: video.duration,
                    width: video.width,
                    height: video.height,
                    supports_streaming: video.supports_streaming,
                },
                caption: block.caption.clone(),
                has_spoiler: block.has_spoiler,
            })
        }
        Block::Animation(block) => {
            let animation = block.animation.as_ref()?;
            Input::Animation(types::InputPageBlockAnimation {
                animation: types::InputAnimation {
                    animation: input_file(&animation.animation),
                    thumbnail: None,
                    added_sticker_file_ids: Vec::new(),
                    duration: animation.duration,
                    width: animation.width,
                    height: animation.height,
                },
                caption: block.caption.clone(),
                has_spoiler: block.has_spoiler,
            })
        }
        Block::Audio(block) => Input::Audio(types::InputPageBlockAudio {
            audio: types::InputAudio {
                audio: input_file(&block.audio.audio),
                album_cover_thumbnail: None,
                duration: block.audio.duration,
                title: block.audio.title.clone(),
                performer: block.audio.performer.clone(),
            },
            caption: block.caption.clone(),
        }),
        Block::Document(block) => Input::Document(types::InputPageBlockDocument {
            document: types::InputDocument {
                document: input_file(&block.document.document),
                thumbnail: None,
                disable_content_type_detection: true,
            },
            caption: block.caption.clone(),
        }),
        Block::VoiceNote(block) => Input::VoiceNote(types::InputPageBlockVoiceNote {
            voice_note: types::InputVoiceNote {
                voice_note: input_file(&block.voice_note.voice),
                duration: block.voice_note.duration,
                waveform: block.voice_note.waveform.clone(),
            },
            caption: block.caption.clone(),
        }),
        Block::Collage(block) => Input::Collage(types::InputPageBlockCollage {
            blocks: inner(&block.blocks)?,
            caption: block.caption.clone(),
        }),
        Block::Slideshow(block) => Input::Slideshow(types::InputPageBlockSlideshow {
            blocks: inner(&block.blocks)?,
            caption: block.caption.clone(),
        }),
        Block::Table(block) => Input::Table(types::InputPageBlockTable {
            caption: block.caption.clone().unwrap_or_else(|| plain("")),
            cells: block.cells.clone(),
            is_bordered: block.is_bordered,
            is_striped: block.is_striped,
            is_compact: block.is_compact,
        }),
        Block::Details(block) => Input::Details(types::InputPageBlockDetails {
            header: block.header.clone(),
            blocks: inner(&block.blocks)?,
            is_open: block.is_open,
        }),
        Block::Map(block) => Input::Map(types::InputPageBlockMap {
            location: block.location.clone(),
            zoom: block.zoom,
            width: block.width,
            height: block.height,
            caption: block.caption.clone(),
        }),
        Block::ButtonRow(block) => Input::ButtonRow(types::InputPageBlockButtonRow {
            buttons: block.buttons.clone(),
            align: block.align.clone(),
        }),
        Block::Cover(block) => return to_input(&block.cover),
        // Only in the pages of an Instant View.
        Block::Title(_)
        | Block::Subtitle(_)
        | Block::AuthorDate(_)
        | Block::Header(_)
        | Block::Subheader(_)
        | Block::Kicker(_)
        | Block::Embedded(_)
        | Block::EmbeddedPost(_)
        | Block::ChatLink(_)
        | Block::RelatedArticles(_)
        // Only from bots.
        | Block::Thinking(_)
        | Block::Unsupported => return None,
    })
}

/// A picked file that Telegram doesn't have yet. Its negative id is only the editor's.
pub fn local_file(path: &std::path::Path) -> File {
    use std::sync::atomic::{AtomicI32, Ordering};
    static LAST: AtomicI32 = AtomicI32::new(0);
    let size = std::fs::metadata(path).map_or(0, |data| data.len() as i64);
    File {
        id: LAST.fetch_sub(1, Ordering::Relaxed) - 1,
        size,
        expected_size: size,
        local: types::LocalFile {
            path: path.to_string_lossy().into_owned(),
            is_downloading_completed: true,
            downloaded_prefix_size: size,
            downloaded_size: size,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn input_file(file: &File) -> InputFile {
    if file.id < 0 {
        InputFile::Local(InputFileLocal {
            path: file.local.path.clone(),
        })
    } else {
        InputFile::Id(InputFileId { id: file.id })
    }
}

/// Blocks, list items and table rows, as Telegram counts them for its limit.
pub fn count(blocks: &[PageBlock]) -> i64 {
    let inner = |block: &PageBlock| match block {
        PageBlock::List(block) => block.items.iter().map(|item| 1 + count(&item.blocks)).sum(),
        PageBlock::BlockQuote(block) => count(&block.blocks),
        PageBlock::ExpandableBlockQuote(block) => count(&block.blocks),
        PageBlock::Collage(block) => count(&block.blocks),
        PageBlock::Slideshow(block) => count(&block.blocks),
        PageBlock::Details(block) => count(&block.blocks),
        PageBlock::Table(block) => block.cells.len() as i64,
        _ => 0,
    };
    blocks.iter().map(|block| 1 + inner(block)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(mark: Mark, level: i32, text: &str) -> Line {
        Line::Text(Kind::Item { mark, level }, plain(text))
    }

    #[test]
    fn an_article_survives_the_way_to_blocks_and_back() {
        let code = Kind::Code {
            language: "rust".to_owned(),
        };
        let lines = vec![
            Line::Text(Kind::Heading(1), plain("Title")),
            Line::Text(Kind::Body, plain("Text")),
            item(Mark::Number, 0, "one"),
            item(Mark::Bullet, 1, "inner"),
            item(Mark::Check(true), 2, "deep"),
            item(Mark::Number, 0, "two"),
            Line::Object(PageBlock::Divider),
            item(Mark::Check(false), 0, "open"),
            Line::Text(Kind::Quote { is_folded: true }, plain("a")),
            Line::Text(Kind::Quote { is_folded: true }, plain("b")),
            Line::Text(Kind::PullQuote, plain("pulled")),
            Line::Text(code, plain("fn main() {}")),
            Line::Text(Kind::Footer, plain("end")),
        ];
        let blocks = blocks_of(&lines);
        assert_eq!(blocks.len(), 9);
        assert_eq!(lines_of(&blocks), lines);
    }

    #[test]
    fn lines_of_one_code_block_stay_together() {
        let code = Kind::Code {
            language: String::new(),
        };
        let lines = [
            Line::Text(code.clone(), plain("a")),
            Line::Text(code.clone(), plain("")),
            Line::Text(code, plain("b")),
        ];
        let blocks = blocks_of(&lines);
        let [PageBlock::Preformatted(block)] = &blocks[..] else {
            panic!("{blocks:?}");
        };
        assert_eq!(crate::modules::rich_message::plain(&block.text), "a\n\nb");
    }

    #[test]
    fn numbers_start_again_after_another_line() {
        let number = |level| Kind::Item {
            mark: Mark::Number,
            level,
        };
        let kinds = [
            number(0),
            number(1),
            number(1),
            number(0),
            number(1),
            Kind::Body,
            number(0),
        ];
        assert_eq!(numbers(kinds.iter().map(Some)), [1, 1, 2, 2, 1, 0, 1]);
    }

    #[test]
    fn a_list_the_editor_cannot_show_is_kept_whole() {
        let from_five = PageBlock::List(types::PageBlockList {
            items: vec![PageBlockListItem {
                label: "5.".to_owned(),
                blocks: vec![paragraph(plain("five"))],
                value: 5,
                r#type: "1".to_owned(),
                ..Default::default()
            }],
        });
        assert_eq!(
            lines_of(std::slice::from_ref(&from_five)),
            [Line::Object(from_five)]
        );
    }

    #[test]
    fn only_rich_formatting_needs_premium() {
        let bold = RichText::Bold(Box::new(types::RichTextBold { text: plain("b") }));
        let marked = RichText::Marked(Box::new(types::RichTextMarked { text: plain("m") }));
        let quote = Line::Text(Kind::Quote { is_folded: false }, bold.clone());
        assert!(!needs_premium(&blocks_of(&[
            Line::Text(Kind::Body, bold),
            quote
        ])));
        assert!(needs_premium(&[paragraph(marked)]));
        assert!(needs_premium(&[PageBlock::Divider]));
    }

    #[test]
    fn empty_lines_are_not_sent() {
        let lines = [
            Line::Text(Kind::Body, plain(" ")),
            Line::Text(Kind::Heading(2), plain("")),
        ];
        assert!(blocks_of(&lines).is_empty());
    }
}
