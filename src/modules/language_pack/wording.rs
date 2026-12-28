//! Makes a text of Telegram's fit where the app has a text of its own.

/// Stand for the values while the text is worked on: letters that no text has.
const FIRST_VALUE: u32 = 0xE000;
const LAST_VALUE: u32 = 0xE0FF;

const ENDINGS: [char; 10] = ['.', ':', '?', '!', '…', '。', '：', '？', '؟', ' '];

/// `ours` is the English text of the app, `theirs` the translation of about the same text in
/// Telegram's words, with `%@` or `%1$@` for the values that the app calls `names`. `None`
/// where it can't stand in for ours.
pub fn fit(ours: &str, theirs: &str, names: &[&str], language: &str) -> Option<String> {
    let mut text = with_marks(theirs, names.len())?;
    let has_markup = ours.contains("</");
    if has_markup {
        text = with_tags(&escaped(&text), ours);
    } else {
        text = without_links(&text).replace("**", "");
        // Most labels read markup, and one with a loose "&" stays empty.
        if text.contains(['&', '<']) && !ours.contains(['&', '<']) {
            return None;
        }
    }
    if !ours.contains('\n') {
        text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    if !ours.starts_with('•') {
        text = text.trim_start_matches(['•', ' ']).to_owned();
    }
    let is_one_word = !text.trim().contains(' ');
    if is_shouted(&text) && !is_shouted(ours) && (is_one_word || !has_capital_nouns(language)) {
        text = calmed(&text);
    }
    text = with_ending_of(&text, ours);
    if ours.trim_start_matches('_').starts_with(char::is_uppercase) {
        text = capitalized(&text);
    }
    if text.is_empty() {
        return None;
    }
    for (value, name) in (FIRST_VALUE..).filter_map(char::from_u32).zip(names) {
        let ours_is_bold = ours.contains(&format!("<b>{{{name}}}</b>"));
        let is_bold = text.contains(&format!("<b>{value}</b>"));
        text = text.replace(
            value,
            &if ours_is_bold && !is_bold {
                format!("<b>{{{name}}}</b>")
            } else {
                format!("{{{name}}}")
            },
        );
    }
    Some(text)
}

/// `%@`, `%d` and `%2$@` become marks, `%%` a percent sign. `None` with more values than the
/// app has.
fn with_marks(text: &str, count: usize) -> Option<String> {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    let mut next = 0;
    while let Some(start) = rest.find('%') {
        result.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        if let Some(after) = rest.strip_prefix('%') {
            result.push('%');
            rest = after;
            continue;
        }
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (place, after) = match rest[digits..].strip_prefix('$') {
            Some(after) if digits > 0 => (rest[..digits].parse::<usize>().ok()?, after),
            _ => (next + 1, rest),
        };
        let Some(after) = ["@", "d", "ld", "s", "u"]
            .iter()
            .find_map(|kind| after.strip_prefix(kind))
        else {
            result.push('%');
            continue;
        };
        if place == 0 || place > count {
            return None;
        }
        next = place;
        result.push(char::from_u32(
            FIRST_VALUE + u32::try_from(place - 1).ok()?,
        )?);
        rest = after;
    }
    result.push_str(rest);
    Some(result)
}

fn is_value(letter: char) -> bool {
    (FIRST_VALUE..=LAST_VALUE).contains(&u32::from(letter))
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// `**bold**` and `[link]()` as the tags that our text has for them.
fn with_tags(text: &str, ours: &str) -> String {
    let mut bold = String::new();
    let parts: Vec<&str> = text.split("**").collect();
    let is_paired = parts.len() % 2 == 1 && ours.contains("<b>");
    for (i, part) in parts.iter().enumerate() {
        match (i, is_paired) {
            (0, _) | (_, false) => {}
            (i, true) => bold.push_str(if i % 2 == 1 { "<b>" } else { "</b>" }),
        }
        bold.push_str(part);
    }
    let link = ours.find("<a ").and_then(|start| {
        ours[start..]
            .find('>')
            .map(|end| &ours[start..=start + end])
    });
    let (open, close) = link.map_or(("", ""), |link| (link, "</a>"));
    replace_links(&bold, open, close)
}

fn without_links(text: &str) -> String {
    replace_links(text, "", "")
}

/// `[label](anything)` as the label between `open` and `close`.
fn replace_links(text: &str, open: &str, close: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('[') {
        let link = rest[start..].find("](").and_then(|middle| {
            let end = rest[start + middle..].find(')')?;
            Some((start + middle, start + middle + end))
        });
        let Some((middle, end)) = link else {
            break;
        };
        result.push_str(&rest[..start]);
        result.push_str(open);
        result.push_str(&rest[start + 1..middle]);
        result.push_str(close);
        rest = &rest[end + 1..];
    }
    result.push_str(rest);
    result
}

/// Telegram for macOS writes its headings in capitals.
fn is_shouted(text: &str) -> bool {
    text.chars().filter(|c| c.is_uppercase()).count() > 1 && !text.contains(char::is_lowercase)
}

/// There, small letters throughout would be wrong.
fn has_capital_nouns(language: &str) -> bool {
    matches!(
        language.split(['-', '_']).next(),
        Some("de" | "lb" | "nds" | "gsw")
    )
}

fn calmed(text: &str) -> String {
    let small = text.to_lowercase();
    let names = ["telegram", "premium", "id", "pin", "url", "qr", "gif"];
    let words: Vec<String> = small
        .split(' ')
        .map(|word| match names.iter().find(|name| **name == word) {
            Some(&name @ ("telegram" | "premium")) => capitalized(name),
            Some(name) => name.to_uppercase(),
            None => word.to_owned(),
        })
        .collect();
    capitalized(&words.join(" "))
}

fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) if !is_value(first) => first.to_uppercase().chain(letters).collect(),
        _ => text.to_owned(),
    }
}

/// Without a full stop or question mark where ours has none, and with our dots.
fn with_ending_of(text: &str, ours: &str) -> String {
    let text = text.trim_end();
    if ours.ends_with('…') {
        return format!("{}…", text.trim_end_matches(ENDINGS));
    }
    if ours.ends_with(ENDINGS) {
        return text.to_owned();
    }
    text.trim_end_matches(ENDINGS).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_get_our_names() {
        let german = "%1$@ hat %2$@ in den Videochat eingeladen";
        assert_eq!(
            fit("{name} invited {people}", german, &["name", "people"], "de").unwrap(),
            "{name} hat {people} in den Videochat eingeladen"
        );
        assert_eq!(
            fit("{done} of {total}", "%2$d: %1$d", &["done", "total"], "de").unwrap(),
            "{total}: {done}"
        );
        assert_eq!(
            fit("{done} of {total}", "%d із %d", &["done", "total"], "uk").unwrap(),
            "{done} із {total}"
        );
        // A form for one may do without the number, but no form may ask for more.
        assert_eq!(fit("{count} day", "day", &["count"], "en").unwrap(), "day");
        assert_eq!(fit("Day", "%d days", &[], "en"), None);
        assert_eq!(
            fit("{count}%", "%d%%", &["count"], "en").unwrap(),
            "{count}%"
        );
        assert_eq!(
            fit("{count}% done", "%1$@% complete", &["count"], "en").unwrap(),
            "{count}% complete"
        );
    }

    #[test]
    fn headings_and_endings_follow_ours() {
        for (ours, theirs, language, expected) in [
            ("Folder Color", "KOLOR FOLDERU", "pl", "Kolor folderu"),
            ("Privacy", "PRIVATSPHÄRE", "de", "Privatsphäre"),
            (
                "Folder Color",
                "FARBE DES ORDNERS",
                "de",
                "FARBE DES ORDNERS",
            ),
            (
                "Try Premium",
                "СПРОБУЙТЕ PREMIUM",
                "uk",
                "Спробуйте Premium",
            ),
            ("Search", "Пошук...", "uk", "Пошук"),
            ("Search…", "Пошук", "uk", "Пошук…"),
            ("Search…", "Пошук...", "uk", "Пошук…"),
            ("Delete the chat", "Видалити чат?", "uk", "Видалити чат"),
            ("Delete the chat?", "Видалити чат?", "uk", "Видалити чат?"),
            ("_Cancel", "abbrechen", "de", "Abbrechen"),
            ("Two sets", "zwei\nPakete", "it", "Zwei Pakete"),
            ("OK", "OK", "it", "OK"),
        ] {
            assert_eq!(fit(ours, theirs, &[], language).unwrap(), expected);
        }
    }

    #[test]
    fn markup_is_kept_only_where_ours_has_it() {
        assert_eq!(
            fit("Delete {name}?", "**%@** löschen?", &["name"], "de").unwrap(),
            "{name} löschen?"
        );
        assert_eq!(
            fit("Sets", "Emoji aus [2 Paketen]()", &[], "de").unwrap(),
            "Emoji aus 2 Paketen"
        );
        let ours = "Forwarded from <b>{name}</b>";
        assert_eq!(
            fit(ours, "Weitergeleitet von %@", &["name"], "de").unwrap(),
            "Weitergeleitet von <b>{name}</b>"
        );
        let ours = "Use <b>{name}</b> on the <a href=\"{url}\">site</a>.";
        assert_eq!(
            fit(ours, "[Hier]() **%@** & <mehr>.", &["name"], "de").unwrap(),
            "<a href=\"{url}\">Hier</a> <b>{name}</b> &amp; &lt;mehr&gt;."
        );
        assert_eq!(fit("Data and Storage", "Daten & Speicher", &[], "de"), None);
        assert_eq!(
            fit("Food & Drink", "Essen & Trinken", &[], "de").unwrap(),
            "Essen & Trinken"
        );
    }
}
