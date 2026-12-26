use gettextrs::gettext;
use tdlib_rs::enums::{Animations, StickerSet, StickerSets, StickerType, Stickers};
use tdlib_rs::functions;
use tdlib_rs::types::{Sticker, StickerSetInfo};

use super::board::{Icon, Item, Section};
use crate::libs::tdlib::{TdError, call, client_id, option_bool, option_integer};

const FOUND_LIMIT: i32 = 100;
const RECENT_LIMIT: usize = 20;

pub async fn set(set_id: i64) -> Result<tdlib_rs::types::StickerSet, TdError> {
    let StickerSet::StickerSet(set) = call(functions::get_sticker_set(set_id, client_id())).await?;
    Ok(set)
}

/// The recent and the favorite stickers, then every set, whose stickers load when it is seen.
pub async fn stickers() -> Result<Vec<Section>, TdError> {
    let StickerSets::StickerSets(sets) = call(functions::get_installed_sticker_sets(
        StickerType::Regular,
        client_id(),
    ))
    .await?;
    let mut recent = list(call(functions::get_recent_stickers(false, client_id())).await);
    recent.truncate(RECENT_LIMIT);

    let sections = [
        section(gettext("Recent"), "ggram-clock-symbolic", recent),
        section(
            gettext("Favorites"),
            "ggram-star-symbolic",
            favorites().await,
        ),
    ];
    let sections = sections.into_iter().filter(|section| section.count > 0);
    Ok(sections.chain(sets.sets.iter().map(section_of)).collect())
}

/// The sets of custom emoji. Without Premium they can be sent only to Saved Messages, whose
/// id is the user's own.
pub async fn emoji_sets(chat_id: i64) -> Vec<Section> {
    let is_allowed = option_bool("is_premium").await == Some(true)
        || option_integer("my_id").await == Some(chat_id);
    if is_allowed {
        installed_emoji().await
    } else {
        Vec::new()
    }
}

pub async fn installed_emoji() -> Vec<Section> {
    let request = functions::get_installed_sticker_sets(StickerType::CustomEmoji, client_id());
    match call(request).await {
        Ok(StickerSets::StickerSets(sets)) => sets.sets.iter().map(section_of).collect(),
        Err(_) => Vec::new(),
    }
}

pub async fn favorites() -> Vec<Sticker> {
    list(call(functions::get_favorite_stickers(client_id())).await)
}

/// By emoji, by keyword, and sets by name.
pub async fn found_stickers(query: String, chat_id: i64) -> Result<Vec<Section>, TdError> {
    let found = call(functions::get_stickers(
        StickerType::Regular,
        query.clone(),
        FOUND_LIMIT,
        chat_id,
        client_id(),
    ))
    .await;
    let StickerSets::StickerSets(sets) = call(functions::search_installed_sticker_sets(
        StickerType::Regular,
        query,
        FOUND_LIMIT,
        client_id(),
    ))
    .await?;
    let found = section(gettext("Results"), "ggram-search-symbolic", list(found));
    let sections = Some(found).filter(|section| section.count > 0).into_iter();
    Ok(sections.chain(sets.sets.iter().map(section_of)).collect())
}

pub async fn gifs() -> Result<Vec<Section>, TdError> {
    let Animations::Animations(saved) = call(functions::get_saved_animations(client_id())).await?;
    let items: Vec<Item> = saved.animations.into_iter().map(Item::gif).collect();
    Ok(vec![Section {
        id: 0,
        title: String::new(),
        icon: Icon::Named("ggram-clock-symbolic"),
        count: items.len(),
        items,
    }])
}

fn list(stickers: Result<Stickers, TdError>) -> Vec<Sticker> {
    stickers.map_or_else(|_| Vec::new(), |Stickers::Stickers(found)| found.stickers)
}

fn section(title: String, icon: &'static str, stickers: Vec<Sticker>) -> Section {
    Section {
        id: 0,
        title,
        icon: Icon::Named(icon),
        count: stickers.len(),
        items: stickers.into_iter().map(Item::sticker).collect(),
    }
}

fn section_of(set: &StickerSetInfo) -> Section {
    let icon = match set.covers.first() {
        Some(cover) => Icon::Sticker(Box::new(cover.clone())),
        None => Icon::Named("ggram-emoji-symbolic"),
    };
    Section {
        id: set.id,
        title: set.title.clone(),
        icon,
        count: usize::try_from(set.size).unwrap_or_default(),
        items: Vec::new(),
    }
}
