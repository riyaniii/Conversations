use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};
use whatsapp::model::{Content, Message};

use super::zoom_image::ZoomImage;
use crate::application::ConversationsApplication;
use crate::integrations::{WhatsApp, media, summary};

#[derive(Clone, Debug)]
pub enum ViewerItem {
    Message(Message),
    Picture { path: Option<PathBuf>, title: String },
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/components/media_viewer.ui")]
    pub struct MediaViewer {
        #[template_child]
        pub window_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub save_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub forward_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub open_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub copy_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub carousel: TemplateChild<adw::Carousel>,
        #[template_child]
        pub navigation_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub zoom_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub zoom_revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub zoom_toggle: TemplateChild<gtk::Button>,
        #[template_child]
        pub caption_label: TemplateChild<gtk::Label>,
        pub items: RefCell<Vec<ViewerItem>>,
        pub pages: RefCell<Vec<gtk::Stack>>,
        pub loaded: RefCell<HashSet<usize>>,
        pub index: Cell<usize>,
        pub handlers: RefCell<Vec<glib::SignalHandlerId>>,
        pub videos: RefCell<std::collections::HashMap<usize, gtk::MediaFile>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MediaViewer {
        const NAME: &'static str = "ConversationsMediaViewer";
        type Type = super::MediaViewer;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
            klass.install_action("viewer.previous", None, |viewer, _, _| viewer.step(-1));
            klass.install_action("viewer.next", None, |viewer, _, _| viewer.step(1));
            klass.install_action("viewer.zoom-in", None, |viewer, _, _| viewer.with_image(ZoomImage::zoom_in));
            klass.install_action("viewer.zoom-out", None, |viewer, _, _| viewer.with_image(ZoomImage::zoom_out));
            klass.install_action("viewer.zoom-best-fit", None, |viewer, _, _| viewer.with_image(ZoomImage::zoom_best_fit));
            klass.install_action("viewer.zoom-original", None, |viewer, _, _| viewer.with_image(ZoomImage::zoom_original));
            klass.install_action("viewer.zoom-toggle", None, |viewer, _, _| {
                viewer.with_image(|image| if image.best_fit() { image.zoom_original() } else { image.zoom_best_fit() });
            });
            klass.install_action("viewer.rotate-right", None, |viewer, _, _| viewer.with_image(|image| image.rotate(1)));
            klass.install_action("viewer.rotate-left", None, |viewer, _, _| viewer.with_image(|image| image.rotate(-1)));
            klass.install_action("viewer.save", None, |viewer, _, _| viewer.save());
            klass.install_action("viewer.copy", None, |viewer, _, _| viewer.copy());
            klass.install_action("viewer.open", None, |viewer, _, _| viewer.open_externally());
            klass.install_action("viewer.forward", None, |viewer, _, _| {
                if let Some(ViewerItem::Message(item)) = viewer.current() {
                    crate::actions::forward(viewer.upcast_ref(), &item.chat, vec![item.id.clone()]);
                }
            });

            let none = gdk::ModifierType::empty();
            let control = gdk::ModifierType::CONTROL_MASK;
            for (name, forward) in [("viewer.seek-back", false), ("viewer.seek-forward", true)] {
                klass.install_action(name, None, move |viewer, _, _| {
                    let imp = viewer.imp();
                    if let Some(media) = imp.videos.borrow().get(&imp.index.get()) {
                        let step = super::super::video_player::seek_step();
                        super::super::video_player::seek_by(media, if forward { step } else { -step });
                    }
                });
            }
            klass.install_action("viewer.play-pause", None, |viewer, _, _| {
                let imp = viewer.imp();
                if let Some(media) = imp.videos.borrow().get(&imp.index.get()) {
                    super::super::video_player::toggle(media);
                }
            });
            for (key, modifiers, action) in [
                (gdk::Key::Left, none, "viewer.previous"),
                (gdk::Key::Right, none, "viewer.next"),
                (gdk::Key::Page_Up, none, "viewer.previous"),
                (gdk::Key::Page_Down, none, "viewer.next"),
                (gdk::Key::plus, none, "viewer.zoom-in"),
                (gdk::Key::equal, none, "viewer.zoom-in"),
                (gdk::Key::KP_Add, none, "viewer.zoom-in"),
                (gdk::Key::plus, control, "viewer.zoom-in"),
                (gdk::Key::equal, control, "viewer.zoom-in"),
                (gdk::Key::minus, none, "viewer.zoom-out"),
                (gdk::Key::KP_Subtract, none, "viewer.zoom-out"),
                (gdk::Key::minus, control, "viewer.zoom-out"),
                (gdk::Key::_0, none, "viewer.zoom-best-fit"),
                (gdk::Key::_0, control, "viewer.zoom-best-fit"),
                (gdk::Key::_1, none, "viewer.zoom-original"),
                (gdk::Key::_1, control, "viewer.zoom-original"),
                (gdk::Key::r, control, "viewer.rotate-right"),
                (gdk::Key::R, control | gdk::ModifierType::SHIFT_MASK, "viewer.rotate-left"),
                (gdk::Key::s, control, "viewer.save"),
                (gdk::Key::c, control, "viewer.copy"),
                (gdk::Key::space, none, "viewer.play-pause"),
                (gdk::Key::Left, gdk::ModifierType::SHIFT_MASK, "viewer.seek-back"),
                (gdk::Key::Right, gdk::ModifierType::SHIFT_MASK, "viewer.seek-forward"),
            ] {
                klass.add_binding_action(key, modifiers, action);
            }
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl MediaViewer {
        #[template_callback]
        fn on_page_changed(&self, index: u32) {
            self.obj().show(index as usize);
        }
    }

    impl ObjectImpl for MediaViewer {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            let client = obj.whatsapp();
            let downloaded = client.connect_closure(
                "downloaded",
                false,
                glib::closure_local!(
                    #[weak]
                    obj,
                    move |_: WhatsApp, chat: String, id: String, path: String| obj.on_downloaded(&chat, &id, &path)
                ),
            );
            self.handlers.replace(vec![downloaded]);
            obj.connect_map(|viewer| {
                let index = viewer.imp().index.get();
                if let Some(page) = viewer.imp().pages.borrow().get(index) {
                    viewer.imp().carousel.scroll_to(page, false);
                }
                viewer.show(index);
            });
        }

        fn dispose(&self) {
            for handler in self.handlers.take() {
                self.obj().whatsapp().disconnect(handler);
            }
        }
    }

    impl WidgetImpl for MediaViewer {}

    impl AdwDialogImpl for MediaViewer {
        fn closed(&self) {
            for media in self.videos.take().into_values() {
                media.pause();
                media.clear();
            }
            self.parent_closed();
        }
    }
}

glib::wrapper! {
    pub struct MediaViewer(ObjectSubclass<imp::MediaViewer>)
        @extends gtk::Widget, adw::Dialog,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl MediaViewer {
    pub fn new(items: Vec<Message>, index: usize) -> Self {
        Self::with_items(items.into_iter().map(ViewerItem::Message).collect(), index)
    }

    pub fn picture(path: Option<PathBuf>, title: &str) -> Self {
        Self::with_items(vec![ViewerItem::Picture { path, title: title.to_owned() }], 0)
    }

    fn with_items(items: Vec<ViewerItem>, index: usize) -> Self {
        let viewer: Self = glib::Object::new();
        let imp = viewer.imp();
        let mut pages = Vec::new();
        for _ in &items {
            let stack = gtk::Stack::new();
            stack.set_transition_type(gtk::StackTransitionType::Crossfade);
            stack.set_hexpand(true);
            stack.set_vexpand(true);
            let spinner = adw::Spinner::new();
            spinner.set_size_request(48, 48);
            spinner.set_halign(gtk::Align::Center);
            spinner.set_valign(gtk::Align::Center);
            stack.add_named(&spinner, Some("loading"));
            imp.carousel.append(&stack);
            pages.push(stack);
        }
        let single = items.len() < 2;
        imp.items.replace(items);
        imp.pages.replace(pages);
        imp.index.set(index);
        imp.navigation_box.set_visible(!single);
        viewer
    }

    pub fn avatar(parent: &impl IsA<gtk::Widget>, id: &str) {
        let client = ConversationsApplication::instance().whatsapp();
        let name = client.display_name(id);
        let small = client.avatar(id);
        let viewer = Self::picture(None, &name);
        let wanted = id.to_owned();
        let handler = client.connect_closure(
            "full-avatar",
            false,
            glib::closure_local!(
                #[weak]
                viewer,
                move |_: WhatsApp, id: String, path: String| {
                    if id != wanted {
                        return;
                    }
                    let path = if path.is_empty() {
                        match &small {
                            Some(small) => small.display().to_string(),
                            None => {
                                viewer.fail(0, &gettext("No Profile Photo"));
                                return;
                            }
                        }
                    } else {
                        path
                    };
                    if let Some(ViewerItem::Picture { path: shown, .. }) = viewer.imp().items.borrow_mut().get_mut(0) {
                        *shown = Some(PathBuf::from(&path));
                    }
                    viewer.imp().loaded.borrow_mut().remove(&0);
                    viewer.load(0);
                }
            ),
        );
        viewer.imp().handlers.borrow_mut().push(handler);
        client.fetch_full_avatar(id);
        viewer.present(Some(parent));
    }

    fn whatsapp(&self) -> WhatsApp {
        ConversationsApplication::instance().whatsapp()
    }

    fn current(&self) -> Option<ViewerItem> {
        self.imp().items.borrow().get(self.imp().index.get()).cloned()
    }

    fn item_path(item: &ViewerItem) -> Option<PathBuf> {
        match item {
            ViewerItem::Message(message) => media(message).and_then(|media| media.path.clone()),
            ViewerItem::Picture { path, .. } => path.clone(),
        }
    }

    fn step(&self, by: i64) {
        let imp = self.imp();
        let next = imp.index.get() as i64 + by;
        if next < 0 {
            return;
        }
        if let Some(page) = imp.pages.borrow().get(next as usize) {
            imp.carousel.scroll_to(page, true);
        }
    }

    fn current_image(&self) -> Option<ZoomImage> {
        let imp = self.imp();
        let page = imp.pages.borrow().get(imp.index.get()).cloned()?;
        page.child_by_name("picture")
            .and_downcast::<gtk::ScrolledWindow>()
            .and_then(|scrolled| scrolled.child())
            .and_downcast::<ZoomImage>()
    }

    fn with_image(&self, act: impl FnOnce(&ZoomImage)) {
        if let Some(image) = self.current_image() {
            act(&image);
        }
    }

    fn show(&self, index: usize) {
        let imp = self.imp();
        let Some(item) = imp.items.borrow().get(index).cloned() else {
            return;
        };
        let count = imp.items.borrow().len();
        imp.index.set(index);
        for near in index.saturating_sub(1)..=(index + 1).min(count - 1) {
            self.load(near);
        }
        for (number, media) in imp.videos.borrow().iter() {
            if *number == index {
                media.play();
            } else {
                media.pause();
            }
        }

        match &item {
            ViewerItem::Message(message) => {
                let sender = if message.from_me {
                    gettext("You")
                } else {
                    message
                        .sender_name
                        .clone()
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| self.whatsapp().display_name(&message.sender))
                };
                imp.window_title.set_title(&sender);
                let mut subtitle = summary::day_and_time(message.timestamp);
                if count > 1 {
                    subtitle = format!("{subtitle} · {} / {count}", index + 1);
                }
                imp.window_title.set_subtitle(&subtitle);
                let caption = match &message.content {
                    Content::Image { caption, .. } | Content::Video { caption, .. } => caption.clone().filter(|text| !text.is_empty()),
                    _ => None,
                };
                imp.caption_label.set_visible(caption.is_some());
                imp.caption_label.set_label(&caption.unwrap_or_default());
            }
            ViewerItem::Picture { title, .. } => {
                imp.window_title.set_title(title);
                imp.window_title.set_subtitle("");
                imp.caption_label.set_visible(false);
            }
        }
        let path = Self::item_path(&item);
        let is_message = matches!(item, ViewerItem::Message(_));
        imp.forward_button.set_visible(is_message);
        imp.save_button.set_sensitive(path.is_some());
        imp.open_button.set_sensitive(path.is_some());
        let action_enabled = |name: &str, on: bool| self.action_set_enabled(name, on);
        action_enabled("viewer.previous", index > 0);
        action_enabled("viewer.next", index + 1 < count);
        self.update_zoom_controls();
    }

    fn update_zoom_controls(&self) {
        let imp = self.imp();
        let image = self.current_image();
        imp.zoom_box.set_visible(image.is_some());
        imp.copy_button.set_sensitive(image.is_some());
        let best_fit = image.as_ref().is_none_or(ZoomImage::best_fit);
        imp.zoom_revealer.set_reveal_child(!best_fit);
        imp.zoom_toggle.set_icon_name(if best_fit { "zoom-original-symbolic" } else { "zoom-fit-best-symbolic" });
        imp.zoom_toggle.set_tooltip_text(Some(&if best_fit { gettext("Original Size") } else { gettext("Best Fit") }));
        imp.carousel.set_interactive(best_fit);
    }

    fn load(&self, index: usize) {
        let imp = self.imp();
        if !imp.loaded.borrow_mut().insert(index) {
            return;
        }
        let Some(item) = imp.items.borrow().get(index).cloned() else {
            return;
        };
        let Some(page) = imp.pages.borrow().get(index).cloned() else {
            return;
        };
        let Some(path) = Self::item_path(&item) else {
            imp.loaded.borrow_mut().remove(&index);
            if let ViewerItem::Message(message) = &item {
                if self.whatsapp().is_phone_only(&message.chat, &message.id) {
                    self.fail(index, &gettext("Only on Your Phone"));
                } else {
                    self.whatsapp().download(&message.chat, &message.id, true);
                }
            }
            return;
        };
        if let ViewerItem::Message(message) = &item
            && matches!(message.content, Content::Video { .. })
        {
            let player = super::video_player::new(&path);
            replace_child(&page, "video", &player.widget);
            page.set_visible_child_name("video");
            if index == imp.index.get() {
                player.media.play();
            }
            imp.videos.borrow_mut().insert(index, player.media);
            return;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = viewer)]
            self,
            async move {
                let texture = gio::spawn_blocking(move || gdk::Texture::from_filename(&path).ok()).await.ok().flatten();
                let Some(texture) = texture else {
                    viewer.fail(index, &gettext("Could Not Show This Picture"));
                    return;
                };
                let image = ZoomImage::default();
                image.set_texture(Some(&texture));
                image.connect_best_fit_notify(glib::clone!(
                    #[weak]
                    viewer,
                    move |_| viewer.update_zoom_controls()
                ));
                let scrolled = gtk::ScrolledWindow::new();
                scrolled.set_child(Some(&image));
                replace_child(&page, "picture", &scrolled);
                page.set_visible_child_name("picture");
                if index == viewer.imp().index.get() {
                    viewer.update_zoom_controls();
                }
            }
        ));
    }

    fn fail(&self, index: usize, title: &str) {
        let Some(page) = self.imp().pages.borrow().get(index).cloned() else {
            return;
        };
        let status = adw::StatusPage::new();
        status.set_icon_name(Some("image-missing-symbolic"));
        status.set_title(title);
        status.add_css_class("compact");
        replace_child(&page, "failed", &status);
        page.set_visible_child_name("failed");
    }

    fn on_downloaded(&self, chat: &str, id: &str, path: &str) {
        let imp = self.imp();
        let mut found = None;
        for (index, item) in imp.items.borrow_mut().iter_mut().enumerate() {
            if let ViewerItem::Message(message) = item
                && message.chat == chat
                && message.id == id
            {
                if let Some(media) = media_mut(message) {
                    media.path = Some(path.into());
                }
                found = Some(index);
            }
        }
        if let Some(index) = found {
            imp.loaded.borrow_mut().remove(&index);
            let current = imp.index.get();
            if index.abs_diff(current) <= 1 {
                self.load(index);
            }
            if index == current {
                self.show(current);
            }
        }
    }

    fn save(&self) {
        let Some(source) = self.current().as_ref().and_then(Self::item_path) else {
            return;
        };
        let dialog = gtk::FileDialog::new();
        if let Some(name) = source.file_name() {
            dialog.set_initial_name(Some(&name.to_string_lossy()));
        }
        dialog.save(self.root().and_downcast_ref::<gtk::Window>(), gio::Cancellable::NONE, move |result| {
            if let Ok(target) = result {
                let source = gio::File::for_path(&source);
                if let Err(error) = source.copy(&target, gio::FileCopyFlags::OVERWRITE, gio::Cancellable::NONE, None) {
                    log::warn!("could not save the attachment: {error}");
                }
            }
        });
    }

    fn copy(&self) {
        if let Some(texture) = self.current_image().and_then(|image| image.texture()) {
            self.clipboard().set_texture(&texture);
            if let Some(window) = ConversationsApplication::instance().window() {
                window.toast(&gettext("Copied"));
            }
        }
    }

    fn open_externally(&self) {
        if let Some(path) = self.current().as_ref().and_then(Self::item_path) {
            gtk::FileLauncher::new(Some(&gio::File::for_path(path))).launch(
                self.root().and_downcast_ref::<gtk::Window>(),
                gio::Cancellable::NONE,
                |_| {},
            );
        }
    }
}

fn replace_child(page: &gtk::Stack, name: &str, child: &impl IsA<gtk::Widget>) {
    if let Some(old) = page.child_by_name(name) {
        page.remove(&old);
    }
    page.add_named(child, Some(name));
}

fn media_mut(message: &mut Message) -> Option<&mut whatsapp::model::Media> {
    match &mut message.content {
        Content::Image { media, .. } | Content::Video { media, .. } => Some(media),
        _ => None,
    }
}

pub fn viewable(message: &Message) -> bool {
    matches!(message.content, Content::Image { .. } | Content::Video { .. })
}
