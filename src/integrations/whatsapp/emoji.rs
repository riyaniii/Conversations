use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmojiStyle {
    #[default]
    System,
    Noto,
    Monochrome,
    Twemoji,
    OpenMoji,
    Apple,
    Facebook,
    CustomDir,
}

impl EmojiStyle {
    pub const ALL: [Self; 8] = [
        Self::System,
        Self::Noto,
        Self::Monochrome,
        Self::Twemoji,
        Self::OpenMoji,
        Self::Apple,
        Self::Facebook,
        Self::CustomDir,
    ];

    pub fn all() -> &'static [Self] {
        &Self::ALL
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Noto => "Noto Color",
            Self::Monochrome => "Monochrome",
            Self::Twemoji => "Twemoji",
            Self::OpenMoji => "OpenMoji",
            Self::Apple => "Apple",
            Self::Facebook => "Facebook",
            Self::CustomDir => "Custom folder",
        }
    }

    pub fn cache_subdir(self) -> Option<&'static str> {
        match self {
            Self::Twemoji => Some("twemoji"),
            Self::OpenMoji => Some("openmoji"),
            Self::Apple => Some("apple"),
            Self::Facebook => Some("facebook"),
            Self::System | Self::Noto | Self::Monochrome | Self::CustomDir => None,
        }
    }
}
