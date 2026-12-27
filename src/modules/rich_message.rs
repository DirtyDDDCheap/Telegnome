//! Rich messages as plain formatted text: for previews, notifications, searching and copying.

use gettextrs::gettext;
use tdlib_rs::enums::{InlineButton, PageBlock, RichText, TextEntityType};
use tdlib_rs::types::{
    FormattedText, PageBlockCaption, PageBlockListItem, TextEntity, TextEntityTypeCustomEmoji,
    TextEntityTypeMentionName, TextEntityTypePreCode, TextEntityTypeTextUrl,
};

use crate::modules::rich_text::utf16_len;

pub fn flatten(blocks: &[PageBlock]) -> FormattedText {
    let mut flat = Flat::default();
    flat.blocks(blocks);
    flat.text
}

pub fn plain(text: &RichText) -> String {
    let mut flat = Flat::default();
    flat.rich(text);
    flat.text.text
}

#[derive(Default)]
struct Flat {
    text: FormattedText,
    /// In UTF-16 units, as Telegram counts.
    length: i32,
}

impl Flat {
    fn push(&mut self, text: &str) {
        self.text.text.push_str(text);
        self.length += utf16_len(text);
    }

    fn new_line(&mut self) {
        if !self.text.text.is_empty() && !self.text.text.ends_with('\n') {
            self.push("\n");
        }
    }

    fn within(&mut self, kind: Option<TextEntityType>, fill: impl FnOnce(&mut Self)) {
        let (offset, index) = (self.length, self.text.entities.len());
        fill(self);
        let length = self.length - offset;
        if let Some(r#type) = kind.filter(|_| length > 0) {
            let entity = TextEntity {
                offset,
                length,
                r#type,
            };
            // Before the ones inside of it.
            self.text.entities.insert(index, entity);
        }
    }

    fn line(&mut self, text: &RichText, kind: Option<TextEntityType>) {
        self.new_line();
        self.within(kind, |flat| flat.rich(text));
    }

    fn caption(&mut self, caption: Option<&PageBlockCaption>) {
        if let Some(caption) = caption {
            self.line(&caption.text, None);
            if let Some(credit) = &caption.credit {
                self.line(credit, None);
            }
        }
    }

    /// A captioned picture speaks for itself, as in the previews of other messages.
    fn media(&mut self, name: String, caption: Option<&PageBlockCaption>) {
        let before = self.length;
        self.caption(caption);
        if self.length == before {
            self.new_line();
            self.push(&name);
        }
    }

    fn quote(&mut self, blocks: &[PageBlock], credit: Option<&RichText>) {
        self.new_line();
        self.within(Some(TextEntityType::BlockQuote), |flat| {
            flat.blocks(blocks);
            if let Some(credit) = credit {
                flat.line(credit, None);
            }
        });
    }

    fn item(&mut self, item: &PageBlockListItem) {
        self.new_line();
        let mark = match (item.has_checkbox, item.is_checked) {
            (true, true) => "☑",
            (true, false) => "☐",
            _ if item.value == 0 => "•",
            _ => &item.label,
        };
        self.push(mark);
        self.push(" ");
        // On the line of its mark.
        let inner = flatten(&item.blocks);
        let start = self.length;
        self.push(&inner.text);
        let moved = inner.entities.into_iter().map(|entity| TextEntity {
            offset: entity.offset + start,
            ..entity
        });
        self.text.entities.extend(moved);
    }

    fn blocks(&mut self, blocks: &[PageBlock]) {
        blocks.iter().for_each(|block| self.block(block));
    }

    fn block(&mut self, block: &PageBlock) {
        use PageBlock as Block;
        let bold = Some(TextEntityType::Bold);
        match block {
            Block::Title(block) => self.line(&block.title, bold),
            Block::Subtitle(block) => self.line(&block.subtitle, None),
            Block::AuthorDate(block) => self.line(&block.author, None),
            Block::Header(block) => self.line(&block.header, bold),
            Block::Subheader(block) => self.line(&block.subheader, bold),
            Block::SectionHeading(block) => self.line(&block.text, bold),
            Block::Kicker(block) => self.line(&block.kicker, None),
            Block::Paragraph(block) => self.line(&block.text, None),
            Block::Footer(block) => self.line(&block.footer, None),
            Block::Thinking(block) => self.line(&block.text, None),
            Block::Preformatted(block) => {
                let language = block.language.clone();
                let kind = if language.is_empty() {
                    TextEntityType::Pre
                } else {
                    TextEntityType::PreCode(TextEntityTypePreCode { language })
                };
                self.line(&block.text, Some(kind));
            }
            Block::MathematicalExpression(block) => {
                self.new_line();
                self.push(&block.expression);
            }
            Block::List(block) => block.items.iter().for_each(|item| self.item(item)),
            Block::BlockQuote(block) => self.quote(&block.blocks, block.credit.as_ref()),
            Block::ExpandableBlockQuote(block) => {
                self.quote(&block.blocks, block.credit.as_ref());
            }
            Block::PullQuote(block) => {
                self.line(&block.text, Some(TextEntityType::Italic));
                if let Some(credit) = &block.credit {
                    self.line(credit, None);
                }
            }
            Block::Photo(block) => self.media(gettext("Photo"), block.caption.as_ref()),
            Block::Video(block) => self.media(gettext("Video"), block.caption.as_ref()),
            Block::Animation(block) => self.media(gettext("GIF"), block.caption.as_ref()),
            Block::Audio(block) => self.media(gettext("Audio"), block.caption.as_ref()),
            Block::Document(block) => {
                self.media(block.document.file_name.clone(), block.caption.as_ref());
            }
            Block::VoiceNote(block) => {
                self.media(gettext("Voice message"), block.caption.as_ref());
            }
            Block::Map(block) => self.media(gettext("Location"), block.caption.as_ref()),
            Block::Cover(block) => self.block(&block.cover),
            Block::Embedded(block) => self.caption(block.caption.as_ref()),
            Block::EmbeddedPost(block) => {
                self.blocks(&block.blocks);
                self.caption(block.caption.as_ref());
            }
            Block::Collage(block) => {
                self.blocks(&block.blocks);
                self.caption(block.caption.as_ref());
            }
            Block::Slideshow(block) => {
                self.blocks(&block.blocks);
                self.caption(block.caption.as_ref());
            }
            Block::ChatLink(block) => {
                self.new_line();
                self.push(&block.title);
            }
            Block::Table(block) => {
                for row in &block.cells {
                    self.new_line();
                    for (index, cell) in row.iter().enumerate() {
                        if index > 0 {
                            self.push(" | ");
                        }
                        if let Some(text) = &cell.text {
                            self.rich(text);
                        }
                    }
                }
                if let Some(caption) = &block.caption {
                    self.line(caption, None);
                }
            }
            Block::Details(block) => {
                self.line(&block.header, bold);
                self.blocks(&block.blocks);
            }
            Block::RelatedArticles(block) => self.line(&block.header, None),
            Block::ButtonRow(block) => {
                self.new_line();
                for (index, button) in block.buttons.iter().enumerate() {
                    if index > 0 {
                        self.push(" ");
                    }
                    self.rich(&button.text);
                }
            }
            Block::Divider | Block::Anchor(_) | Block::Unsupported => {}
        }
    }

    fn rich(&mut self, text: &RichText) {
        use TextEntityType as Kind;
        match text {
            RichText::Plain(plain) => self.push(&plain.text),
            RichText::RichTexts(several) => several.texts.iter().for_each(|text| self.rich(text)),
            RichText::Bold(inner) => self.styled(Kind::Bold, &inner.text),
            RichText::Italic(inner) => self.styled(Kind::Italic, &inner.text),
            RichText::Underline(inner) => self.styled(Kind::Underline, &inner.text),
            RichText::Strikethrough(inner) => self.styled(Kind::Strikethrough, &inner.text),
            RichText::Spoiler(inner) => self.styled(Kind::Spoiler, &inner.text),
            RichText::Fixed(inner) => self.styled(Kind::Code, &inner.text),
            RichText::Mention(inner) => self.styled(Kind::Mention, &inner.text),
            RichText::Url(link) => self.link(link.url.clone(), &link.text),
            RichText::EmailAddress(mail) => self.styled(Kind::EmailAddress, &mail.text),
            RichText::PhoneNumber(phone) => self.styled(Kind::PhoneNumber, &phone.text),
            RichText::MentionName(mention) => {
                let kind = Kind::MentionName(TextEntityTypeMentionName {
                    user_id: mention.user_id,
                });
                self.styled(kind, &mention.text);
            }
            RichText::CustomEmoji(emoji) => {
                let kind = Kind::CustomEmoji(TextEntityTypeCustomEmoji {
                    custom_emoji_id: emoji.custom_emoji_id,
                });
                self.within(Some(kind), |flat| flat.push(&emoji.alternative_text));
            }
            RichText::MathematicalExpression(math) => self.push(&math.expression),
            RichText::Button(button) => {
                let InlineButton::InlineButton(button) = &button.button;
                self.rich(&button.text);
            }
            RichText::Subscript(inner) => self.rich(&inner.text),
            RichText::Superscript(inner) => self.rich(&inner.text),
            RichText::Marked(inner) => self.rich(&inner.text),
            RichText::DateTime(inner) => self.rich(&inner.text),
            RichText::Hashtag(inner) => self.rich(&inner.text),
            RichText::Cashtag(inner) => self.rich(&inner.text),
            RichText::BankCardNumber(inner) => self.rich(&inner.text),
            RichText::TonAddress(inner) => self.rich(&inner.text),
            RichText::BotCommand(inner) => self.rich(&inner.text),
            RichText::Diff(change) => self.rich(&change.text),
            RichText::Reference(reference) => self.rich(&reference.text),
            RichText::ReferenceLink(link) => self.rich(&link.text),
            RichText::AnchorLink(link) => self.rich(&link.text),
            RichText::Anchor(_) | RichText::Icon(_) => {}
        }
    }

    fn styled(&mut self, kind: TextEntityType, text: &RichText) {
        self.within(Some(kind), |flat| flat.rich(text));
    }

    fn link(&mut self, url: String, text: &RichText) {
        self.styled(TextEntityType::TextUrl(TextEntityTypeTextUrl { url }), text);
    }
}
