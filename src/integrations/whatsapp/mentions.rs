use crate::i18n::{self, Locale};
use crate::model::MentionRef;

pub const ALL_USER: &str = "all";
pub const ALL_ID: &str = "mention-all";
pub const ALL_FLAG: u32 = 1;
pub const OPEN_LIMIT: usize = 32;

pub fn everyone_ref() -> MentionRef {
    MentionRef {
        user: ALL_USER.to_owned(),
        id: ALL_ID.to_owned(),
    }
}

pub fn is_everyone(mention: &MentionRef) -> bool {
    mention.id == ALL_ID
}

pub fn names_us(mention: &MentionRef, ours: &[&str]) -> bool {
    is_everyone(mention)
        || ours.contains(&mention.id.as_str())
        || ours
            .iter()
            .any(|id| id.split('@').next() == Some(mention.user.as_str()))
}

pub fn push_everyone(mentions: &mut Vec<MentionRef>) {
    if !mentions.iter().any(is_everyone) {
        mentions.push(everyone_ref());
    }
}

pub fn push_everyone_id(ids: &mut Vec<String>) {
    if !ids.iter().any(|id| id == ALL_ID) {
        ids.push(ALL_ID.to_owned());
    }
}

pub fn flagged(bits: Option<u32>) -> bool {
    bits.is_some_and(|bits| bits & ALL_FLAG != 0)
}

pub fn with_flag(bits: Option<u32>) -> u32 {
    bits.unwrap_or(0) | ALL_FLAG
}

pub fn without_flag(bits: Option<u32>) -> Option<u32> {
    let cleared = bits.unwrap_or(0) & !ALL_FLAG;
    (cleared != 0).then_some(cleared)
}

pub fn everyone_alias(locale: Locale) -> String {
    let alias = i18n::pgettext(locale, "mention", "all");
    let alias = alias.trim();
    if alias.is_empty() || alias.chars().any(char::is_whitespace) {
        ALL_USER.to_owned()
    } else {
        alias.to_owned()
    }
}

pub fn has_everyone_token(text: &str) -> bool {
    text.char_indices()
        .any(|(at, character)| character == '@' && everyone_token_end(text, at).is_some())
}

pub fn everyone_token_end(text: &str, at: usize) -> Option<usize> {
    token_end(text, at, ALL_USER, false)
}

pub fn rewrite_alias(text: &mut String, alias: &str) -> bool {
    let alias = alias.trim();
    if !alias.is_empty()
        && !alias.eq_ignore_ascii_case(ALL_USER)
        && !alias.chars().any(char::is_whitespace)
    {
        let mut out = String::with_capacity(text.len());
        let mut skip_until = 0;
        for (at, character) in text.char_indices() {
            if at < skip_until {
                continue;
            }
            if character == '@'
                && let Some(end) = token_end(text, at, alias, true)
            {
                out.push_str("@all");
                skip_until = end;
                continue;
            }
            out.push(character);
        }
        *text = out;
    }
    has_everyone_token(text)
}

pub fn everyone_query_matches(query: &str, alias: &str) -> bool {
    let query = query.trim().trim_start_matches('@').to_lowercase();
    query.is_empty() || ALL_USER.starts_with(&query) || alias.to_lowercase().starts_with(&query)
}

pub fn spell_out(text: &str, names: &[(String, String)]) -> String {
    if names.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (at, _) in text.match_indices('@') {
        if at < copied || !boundary_before(text, at) {
            continue;
        }
        let digits = text[at + 1..]
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(text.len() - at - 1);
        let user = &text[at + 1..at + 1 + digits];
        let Some((_, name)) = names
            .iter()
            .find(|(known, name)| !user.is_empty() && known == user && !name.is_empty())
        else {
            continue;
        };
        out.push_str(&text[copied..at]);
        out.push('@');
        out.push_str(name);
        copied = at + 1 + digits;
    }
    out.push_str(&text[copied..]);
    out
}

fn token_end(text: &str, at: usize, token: &str, ignore_case: bool) -> Option<usize> {
    if !text.get(at..)?.starts_with('@') || !boundary_before(text, at) {
        return None;
    }
    let rest = text.get(at + 1..)?;
    let len = if ignore_case {
        starts_with_ignore_case(rest, token)?
    } else if rest.starts_with(token) {
        token.len()
    } else {
        return None;
    };
    let end = at + 1 + len;
    boundary_after(text, end).then_some(end)
}

fn boundary_before(text: &str, at: usize) -> bool {
    text[..at].chars().next_back().is_none_or(|prev| {
        !prev.is_ascii_alphanumeric() && !matches!(prev, '_' | '@' | '.' | '+' | '-')
    })
}

fn boundary_after(text: &str, end: usize) -> bool {
    text[end..]
        .chars()
        .next()
        .is_none_or(|next| next != '_' && !next.is_alphanumeric())
}

fn starts_with_ignore_case(text: &str, alias: &str) -> Option<usize> {
    let mut chars = text.chars();
    let mut bytes = 0;
    for expected in alias.chars() {
        let found = chars.next()?;
        if !same_letter(expected, found) {
            return None;
        }
        bytes += found.len_utf8();
    }
    Some(bytes)
}

fn same_letter(left: char, right: char) -> bool {
    left == right || left.to_lowercase().eq(right.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_forward_spells_out_the_people_it_names() {
        let names = [
            ("100000000001".to_owned(), "Ada Lovelace".to_owned()),
            ("4915700000002".to_owned(), "+49 157 00000002".to_owned()),
        ];
        assert_eq!(
            spell_out("@100000000001 and (@4915700000002), see @all", &names),
            "@Ada Lovelace and (@+49 157 00000002), see @all"
        );
        assert_eq!(
            spell_out(
                "@1000000000012 a@100000000001 @999999999 @100000000001.",
                &names
            ),
            "@1000000000012 a@100000000001 @999999999 @Ada Lovelace."
        );
        assert_eq!(spell_out("@", &names), "@");
        assert_eq!(spell_out("@100000000001", &[]), "@100000000001");
    }

    #[test]
    fn the_wire_token_is_a_whole_word() {
        assert!(has_everyone_token("Hello @all"));
        assert!(has_everyone_token("@all"));
        assert!(has_everyone_token("(@all)"));
        assert!(has_everyone_token("see @all."));
        assert!(!has_everyone_token("@alligator"));
        assert!(!has_everyone_token("mail@all.com"));
        assert!(!has_everyone_token("me@all.com"));
        assert!(!has_everyone_token("@all_"));
        assert!(!has_everyone_token("@all1"));
        assert!(!has_everyone_token(".@all"));
        assert!(!has_everyone_token("@ALL"));
        assert!(!has_everyone_token("@All"));
    }

    #[test]
    fn a_localized_alias_becomes_the_wire_token() {
        let mut text = "hallo @alle und @Alle, nicht mail@alle.com oder @alleX".to_owned();
        assert!(rewrite_alias(&mut text, "alle"));
        assert_eq!(text, "hallo @all und @all, nicht mail@alle.com oder @alleX");

        let mut english = "@ALL stays, and so does @alle".to_owned();
        assert!(!rewrite_alias(&mut english, "all"));
        assert_eq!(english, "@ALL stays, and so does @alle");

        let mut already = "ping @all".to_owned();
        assert!(rewrite_alias(&mut already, "alle"));
        assert_eq!(already, "ping @all");
    }

    #[test]
    fn the_picker_query_matches_either_word() {
        assert!(everyone_query_matches("", "tous"));
        assert!(everyone_query_matches("a", "tous"));
        assert!(everyone_query_matches("all", "tous"));
        assert!(everyone_query_matches("t", "tous"));
        assert!(everyone_query_matches("Tous", "tous"));
        assert!(everyone_query_matches("@to", "tous"));
        assert!(!everyone_query_matches("tom", "tous"));
        assert!(!everyone_query_matches("tousa", "tous"));
        assert!(everyone_query_matches("所", "所有人"));
        assert!(!everyone_query_matches("人", "所有人"));
    }

    #[test]
    fn the_flag_keeps_other_bits() {
        assert_eq!(with_flag(None), 1);
        assert_eq!(with_flag(Some(2)), 3);
        assert_eq!(without_flag(Some(1)), None);
        assert_eq!(without_flag(Some(3)), Some(2));
        assert_eq!(without_flag(None), None);
        assert!(flagged(Some(1)));
        assert!(!flagged(Some(2)));
        assert!(!flagged(None));
    }
}
