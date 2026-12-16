use adw::prelude::*;
use gtk::{gdk, gio, glib};

const ACCENT_COLORS: [(&str, adw::AccentColor); 9] = [
    ("blue", adw::AccentColor::Blue),
    ("teal", adw::AccentColor::Teal),
    ("green", adw::AccentColor::Green),
    ("yellow", adw::AccentColor::Yellow),
    ("orange", adw::AccentColor::Orange),
    ("red", adw::AccentColor::Red),
    ("pink", adw::AccentColor::Pink),
    ("purple", adw::AccentColor::Purple),
    ("slate", adw::AccentColor::Slate),
];

const AMOLED_CSS: &str = "
@define-color window_bg_color #000000;
@define-color window_fg_color #ffffff;
@define-color view_bg_color #000000;
@define-color view_fg_color #ffffff;
@define-color headerbar_bg_color #000000;
@define-color headerbar_fg_color #ffffff;
@define-color headerbar_border_color rgba(255, 255, 255, 0.12);
@define-color headerbar_backdrop_color #000000;
@define-color headerbar_shade_color rgba(0, 0, 6, 0.36);
@define-color headerbar_darker_shade_color rgba(0, 0, 12, 0.9);
@define-color sidebar_bg_color #000000;
@define-color sidebar_fg_color #ffffff;
@define-color sidebar_backdrop_color #000000;
@define-color sidebar_shade_color rgba(0, 0, 6, 0.25);
@define-color sidebar_border_color rgba(255, 255, 255, 0.12);
@define-color secondary_sidebar_bg_color #000000;
@define-color secondary_sidebar_fg_color #ffffff;
@define-color secondary_sidebar_backdrop_color #000000;
@define-color secondary_sidebar_shade_color rgba(0, 0, 6, 0.25);
@define-color secondary_sidebar_border_color rgba(255, 255, 255, 0.12);
@define-color card_bg_color rgba(255, 255, 255, 0.08);
@define-color card_fg_color #ffffff;
@define-color card_shade_color rgba(0, 0, 6, 0.36);
@define-color dialog_bg_color #000000;
@define-color dialog_fg_color #ffffff;
@define-color popover_bg_color #0a0a0a;
@define-color popover_fg_color #ffffff;
@define-color popover_shade_color rgba(0, 0, 6, 0.25);
@define-color thumbnail_bg_color #111111;
@define-color thumbnail_fg_color #ffffff;
@define-color shade_color rgba(0, 0, 6, 0.25);
@define-color scrollbar_outline_color rgba(0, 0, 12, 0.95);

:root {
    --window-bg-color: #000000;
    --window-fg-color: #ffffff;
    --view-bg-color: #000000;
    --view-fg-color: #ffffff;
    --headerbar-bg-color: #000000;
    --headerbar-fg-color: #ffffff;
    --headerbar-border-color: rgba(255, 255, 255, 0.12);
    --headerbar-backdrop-color: #000000;
    --headerbar-shade-color: rgba(0, 0, 6, 0.36);
    --headerbar-darker-shade-color: rgba(0, 0, 12, 0.9);
    --sidebar-bg-color: #000000;
    --sidebar-fg-color: #ffffff;
    --sidebar-backdrop-color: #000000;
    --sidebar-border-color: rgba(255, 255, 255, 0.12);
    --sidebar-shade-color: rgba(0, 0, 6, 0.25);
    --secondary-sidebar-bg-color: #000000;
    --secondary-sidebar-fg-color: #ffffff;
    --secondary-sidebar-backdrop-color: #000000;
    --secondary-sidebar-border-color: rgba(255, 255, 255, 0.12);
    --secondary-sidebar-shade-color: rgba(0, 0, 6, 0.25);
    --card-bg-color: rgba(255, 255, 255, 0.08);
    --card-fg-color: #ffffff;
    --card-shade-color: rgba(0, 0, 6, 0.36);
    --dialog-bg-color: #000000;
    --dialog-fg-color: #ffffff;
    --popover-bg-color: #0a0a0a;
    --popover-fg-color: #ffffff;
    --popover-shade-color: rgba(0, 0, 6, 0.25);
    --thumbnail-bg-color: #111111;
    --thumbnail-fg-color: #ffffff;
    --shade-color: rgba(0, 0, 6, 0.25);
    --scrollbar-outline-color: rgba(0, 0, 12, 0.95);
}
";

pub fn install(settings: &gio::Settings) {
    let provider = gtk::CssProvider::new();
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }

    let manager = adw::StyleManager::default();
    apply(settings, &provider, &manager);

    settings.connect_changed(
        Some("theme"),
        glib::clone!(
            #[weak]
            provider,
            move |settings, _| apply(settings, &provider, &adw::StyleManager::default())
        ),
    );
    settings.connect_changed(
        Some("accent-color"),
        glib::clone!(
            #[weak]
            provider,
            move |settings, _| apply(settings, &provider, &adw::StyleManager::default())
        ),
    );

    manager.connect_dark_notify(glib::clone!(
        #[weak]
        provider,
        #[strong]
        settings,
        move |manager| apply(&settings, &provider, manager)
    ));
}

fn apply(settings: &gio::Settings, provider: &gtk::CssProvider, manager: &adw::StyleManager) {
    let theme = settings.string("theme");
    let (scheme, explicit_dark) = match theme.as_str() {
        "light" => (adw::ColorScheme::ForceLight, Some(false)),
        "dark" => (adw::ColorScheme::ForceDark, Some(true)),
        "amoled" => (adw::ColorScheme::ForceDark, Some(true)),
        _ => (adw::ColorScheme::Default, None),
    };
    manager.set_color_scheme(scheme);
    let dark = explicit_dark.unwrap_or_else(|| manager.is_dark());

    let mut css = String::new();
    if theme == "amoled" {
        css.push_str(AMOLED_CSS);
    }

    let accent = settings.string("accent-color");
    if let Some((_, color)) = ACCENT_COLORS
        .iter()
        .find(|(key, _)| *key == accent.as_str())
    {
        let background = hex(color.to_rgba());
        let standalone = hex(color.to_standalone_rgba(dark));
        css.push_str(&format!(
            "@define-color accent_bg_color {background};\n\
             @define-color accent_fg_color #ffffff;\n\
             @define-color accent_color {standalone};\n\
             :root {{\n\
                 --accent-bg-color: {background};\n\
                 --accent-fg-color: #ffffff;\n\
                 --accent-color: {standalone};\n\
             }}\n"
        ));
    }

    provider.load_from_string(&css);
}

fn hex(color: gdk::RGBA) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (color.red() * 255.0).round() as u8,
        (color.green() * 255.0).round() as u8,
        (color.blue() * 255.0).round() as u8
    )
}

pub const THEME_KEYS: [&str; 4] = ["system", "light", "dark", "amoled"];

pub fn theme_index(key: &str) -> u32 {
    THEME_KEYS
        .iter()
        .position(|theme| *theme == key)
        .unwrap_or(0) as u32
}

pub fn accent_index(key: &str) -> u32 {
    if key == "default" {
        return 0;
    }
    ACCENT_COLORS
        .iter()
        .position(|(accent, _)| *accent == key)
        .map(|index| index as u32 + 1)
        .unwrap_or(0)
}

pub fn accent_key(index: u32) -> &'static str {
    if index == 0 {
        return "default";
    }
    ACCENT_COLORS
        .get(index as usize - 1)
        .map(|(key, _)| *key)
        .unwrap_or("default")
}

pub fn accent_rgba() -> gdk::RGBA {
    let settings = crate::application::ConversationsApplication::instance().settings();
    let accent = settings.string("accent-color");
    match ACCENT_COLORS
        .iter()
        .find(|(key, _)| *key == accent.as_str())
    {
        Some((_, color)) => color.to_standalone_rgba(adw::StyleManager::default().is_dark()),
        None => adw::StyleManager::default().accent_color_rgba(),
    }
}
