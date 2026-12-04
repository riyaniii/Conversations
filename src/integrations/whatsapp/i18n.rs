use std::borrow::Cow;

use serde::{Deserialize, Serialize};

pub fn gettext(_locale: Locale, msgid: &str) -> Cow<'static, str> {
    Cow::Owned(gettextrs::gettext(msgid))
}

pub fn ngettext(_locale: Locale, singular: &str, plural: &str, count: u64) -> Cow<'static, str> {
    let count = u32::try_from(count).unwrap_or(u32::MAX);
    Cow::Owned(gettextrs::ngettext(singular, plural, count))
}

pub fn pgettext(_locale: Locale, context: &str, msgid: &str) -> Cow<'static, str> {
    Cow::Owned(gettextrs::pgettext(context, msgid))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Locale {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "pt-BR")]
    PortugueseBrazil,
    #[serde(rename = "de")]
    German,
    #[serde(rename = "es")]
    Spanish,
    #[serde(rename = "it")]
    Italian,
    #[serde(rename = "fr")]
    French,
    #[serde(rename = "ru")]
    Russian,
    #[serde(rename = "zh-Hans")]
    ChineseSimplified,
    #[serde(rename = "zh-Hant")]
    ChineseTraditional,
    #[serde(rename = "tr")]
    Turkish,
    #[serde(rename = "id")]
    Indonesian,
    #[serde(rename = "nl")]
    Dutch,
}

impl Locale {
    pub const ALL: [Locale; 12] = [
        Self::English,
        Self::PortugueseBrazil,
        Self::German,
        Self::Spanish,
        Self::Italian,
        Self::French,
        Self::Russian,
        Self::ChineseSimplified,
        Self::ChineseTraditional,
        Self::Turkish,
        Self::Indonesian,
        Self::Dutch,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::PortugueseBrazil => "Português (Brasil)",
            Self::German => "Deutsch",
            Self::Spanish => "Español",
            Self::Italian => "Italiano",
            Self::French => "Français",
            Self::Russian => "Русский",
            Self::ChineseSimplified => "简体中文",
            Self::ChineseTraditional => "繁體中文",
            Self::Turkish => "Türkçe",
            Self::Indonesian => "Bahasa Indonesia",
            Self::Dutch => "Nederlands",
        }
    }

    pub fn from_system(identifier: &str) -> Option<Locale> {
        let identifier = identifier.split(['.', '@']).next().unwrap_or_default();
        let mut parts = identifier.split(['-', '_']).map(str::to_ascii_lowercase);
        let language = parts.next()?;
        let mut script = None;
        let mut region = None;
        for part in parts {
            if part.len() == 4 {
                script = Some(part);
            } else if region.is_none() {
                region = Some(part);
            }
        }
        Self::from_parts(&language, script.as_deref(), region.as_deref())
    }

    fn from_parts(language: &str, script: Option<&str>, region: Option<&str>) -> Option<Locale> {
        Some(match language {
            "en" => Self::English,
            "pt" => Self::PortugueseBrazil,
            "de" => Self::German,
            "es" => Self::Spanish,
            "it" => Self::Italian,
            "fr" => Self::French,
            "ru" => Self::Russian,
            "tr" => Self::Turkish,
            "id" => Self::Indonesian,
            "nl" => Self::Dutch,
            "zh" => match (script, region) {
                (Some("hans"), _) => Self::ChineseSimplified,
                (Some("hant"), _) => Self::ChineseTraditional,
                (_, Some("tw" | "hk" | "mo" | "cht")) => Self::ChineseTraditional,
                _ => Self::ChineseSimplified,
            },
            _ => return None,
        })
    }
}

pub fn detect() -> Locale {
    if cfg!(test) {
        return Locale::English;
    }
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .and_then(|value| Locale::from_system(&value))
        .unwrap_or_default()
}

pub fn resolve(interface_language: Option<Locale>) -> Locale {
    interface_language.unwrap_or_else(detect)
}

