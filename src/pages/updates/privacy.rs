use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use whatsapp::backend::Command;
use whatsapp::model::StatusAudience;

use crate::application::ConversationsApplication;
use crate::components::set_avatar_image;
use crate::integrations::WhatsApp;

fn whatsapp() -> WhatsApp {
    ConversationsApplication::instance().whatsapp()
}

pub fn open(parent: &gtk::Widget) {
    let engine = whatsapp();
    engine.send(Command::LoadStatusPrivacy);
    let (audience, people) = engine.status_privacy().unwrap_or_default();
    let chosen: Rc<RefCell<(StatusAudience, BTreeSet<String>)>> =
        Rc::new(RefCell::new((audience, people.into_iter().collect())));

    let dialog = adw::Dialog::new();
    dialog.set_title(&gettext("Status Privacy"));
    dialog.set_content_width(420);
    dialog.set_content_height(600);
    let navigation = adw::NavigationView::new();
    dialog.set_child(Some(&navigation));

    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    group.set_title(&gettext("Who can see my status updates"));
    group.set_description(Some(&gettext("Changes don’t affect status updates you’ve already sent.")));
    page.add(&group);

    let mut first: Option<gtk::CheckButton> = None;
    let rows: Vec<(StatusAudience, adw::ActionRow, gtk::CheckButton)> = [
        (StatusAudience::Contacts, gettext("My Contacts")),
        (StatusAudience::ContactsExcept, gettext("My Contacts Except…")),
        (StatusAudience::OnlyShareWith, gettext("Only Share With…")),
    ]
    .into_iter()
    .map(|(audience, title)| {
        let row = adw::ActionRow::new();
        row.set_title(&title);
        let check = gtk::CheckButton::new();
        match &first {
            Some(first) => check.set_group(Some(first)),
            None => first = Some(check.clone()),
        }
        row.add_prefix(&check);
        row.set_activatable_widget(Some(&check));
        if audience != StatusAudience::Contacts {
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        }
        group.add(&row);
        (audience, row, check)
    })
    .collect();

    let refresh = Rc::new(glib::clone!(
        #[strong]
        chosen,
        #[strong]
        rows,
        move || {
            let (audience, people) = &*chosen.borrow();
            for (kind, row, check) in &rows {
                check.set_active(kind == audience);
                if *kind != StatusAudience::Contacts {
                    let count = if kind == audience { people.len() } else { 0 };
                    row.set_subtitle(&if count > 0 {
                        gettextrs::ngettext("{} contact", "{} contacts", count as u32).replace("{}", &count.to_string())
                    } else {
                        String::new()
                    });
                }
            }
        }
    ));
    refresh();

    for (audience, row, check) in &rows {
        let audience = *audience;
        let (chosen, refresh, navigation) = (chosen.clone(), refresh.clone(), navigation.clone());
        check.connect_toggled(glib::clone!(
            #[strong]
            chosen,
            move |check| {
                if check.is_active() && chosen.borrow().0 != audience {
                    let mut state = chosen.borrow_mut();
                    state.0 = audience;
                    state.1.clear();
                }
            }
        ));
        if audience != StatusAudience::Contacts {
            row.connect_activated(move |_| {
                chosen.borrow_mut().0 = audience;
                navigation.push(&people_page(audience, chosen.clone(), refresh.clone()));
            });
        }
    }

    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_show_end_title_buttons(false);
    let cancel = gtk::Button::with_mnemonic(&gettext("_Cancel"));
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    let save = gtk::Button::with_mnemonic(&gettext("_Save"));
    save.add_css_class("suggested-action");
    save.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[strong]
        chosen,
        move |_| {
            let (audience, people) = chosen.borrow().clone();
            whatsapp().send(Command::SetStatusPrivacy { audience, people: people.into_iter().collect() });
            dialog.close();
        }
    ));
    header.pack_start(&cancel);
    header.pack_end(&save);
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&page));
    navigation.add(&adw::NavigationPage::new(&toolbar, &gettext("Status Privacy")));

    let handler = engine.connect_closure(
        "status-privacy-changed",
        false,
        glib::closure_local!(
            #[strong]
            chosen,
            #[strong]
            refresh,
            move |client: WhatsApp| {
                if let Some((audience, people)) = client.status_privacy() {
                    *chosen.borrow_mut() = (audience, people.into_iter().collect());
                    refresh();
                }
            }
        ),
    );
    let handler = RefCell::new(Some(handler));
    dialog.connect_closed(move |_| {
        if let Some(handler) = handler.borrow_mut().take() {
            whatsapp().disconnect(handler);
        }
    });
    dialog.present(Some(parent));
}

fn people_page(
    audience: StatusAudience,
    chosen: Rc<RefCell<(StatusAudience, BTreeSet<String>)>>,
    refresh: Rc<dyn Fn()>,
) -> adw::NavigationPage {
    let engine = whatsapp();
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some(&gettext("Search contacts")));
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    list.set_valign(gtk::Align::Start);
    for (id, name) in engine.contacts() {
        let row = adw::ActionRow::new();
        row.set_title(&glib::markup_escape_text(&name));
        if let Some(phone) = whatsapp::model::phone_of(&id) {
            row.set_subtitle(&whatsapp::util::phone(phone));
        }
        let avatar = adw::Avatar::new(36, Some(&name), true);
        set_avatar_image(&avatar, engine.avatar(&id).as_deref());
        row.add_prefix(&avatar);
        let check = gtk::CheckButton::new();
        check.set_valign(gtk::Align::Center);
        check.set_active(chosen.borrow().1.contains(&id));
        let (chosen, refresh) = (chosen.clone(), refresh.clone());
        check.connect_toggled(move |check| {
            {
                let mut state = chosen.borrow_mut();
                state.0 = audience;
                if check.is_active() {
                    state.1.insert(id.clone());
                } else {
                    state.1.remove(&id);
                }
            }
            refresh();
        });
        row.add_suffix(&check);
        row.set_activatable_widget(Some(&check));
        list.append(&row);
    }
    list.set_filter_func(glib::clone!(
        #[weak]
        search,
        #[upgrade_or]
        true,
        move |row| {
            let query = search.text().to_lowercase();
            query.trim().is_empty()
                || row
                    .downcast_ref::<adw::ActionRow>()
                    .is_some_and(|row| row.title().to_lowercase().contains(query.trim()))
        }
    ));
    search.connect_search_changed(glib::clone!(
        #[weak]
        list,
        move |_| list.invalidate_filter()
    ));
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.append(&search);
    content.append(&list);
    let clamp = adw::Clamp::new();
    clamp.set_margin_top(6);
    clamp.set_margin_bottom(18);
    clamp.set_margin_start(12);
    clamp.set_margin_end(12);
    clamp.set_child(Some(&content));
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
    scrolled.set_child(Some(&clamp));
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&scrolled));
    let title = if audience == StatusAudience::ContactsExcept {
        gettext("Hide Status From…")
    } else {
        gettext("Share Status With…")
    };
    adw::NavigationPage::new(&toolbar, &title)
}
