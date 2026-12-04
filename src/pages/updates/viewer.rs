use std::cell::{Cell, RefCell};
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};
use whatsapp::backend::Command;
use whatsapp::extras::{StatusEntry, StatusKind};

use crate::application::ConversationsApplication;
use crate::components::{images, set_avatar_image};
use crate::integrations::summary;

const SHOWN_FOR: Duration = Duration::from_secs(6);
const TICK: Duration = Duration::from_millis(40);
const HOLD_AFTER: Duration = Duration::from_millis(220);
const QUICK_REACTIONS: [&str; 6] = ["😂", "😮", "😍", "😢", "👏", "🔥"];

const PAUSED_BY_USER: u8 = 1;
const PAUSED_BY_HOLD: u8 = 2;
const PAUSED_BY_TYPING: u8 = 4;
const PAUSED_BY_LOADING: u8 = 8;

thread_local! {
    static RETIRING: RefCell<Vec<gtk::MediaFile>> = const { RefCell::new(Vec::new()) };
}

fn retire(media: gtk::MediaFile) {
    let release = |media: &gtk::MediaFile| {
        let media = media.clone();
        glib::timeout_add_seconds_local_once(3, move || {
            RETIRING.with(|retiring| retiring.borrow_mut().retain(|kept| *kept != media));
        });
    };
    if media.is_prepared() || media.error().is_some() {
        release(&media);
    } else {
        let done = move |media: &gtk::MediaFile| {
            if media.is_prepared() || media.error().is_some() {
                media.pause();
                release(media);
            }
        };
        media.connect_prepared_notify(done);
        media.connect_error_notify(done);
    }
    RETIRING.with(|retiring| retiring.borrow_mut().push(media));
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/pages/updates/viewer.ui")]
    pub struct StatusViewer {
        #[template_child]
        pub toasts: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub segments: TemplateChild<gtk::Box>,
        #[template_child]
        pub avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub name_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub time_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub save_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub mute_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub pause_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub stage: TemplateChild<gtk::Overlay>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub text_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub picture: TemplateChild<gtk::Picture>,
        #[template_child]
        pub previous_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub next_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub caption_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub reply_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub views_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub views_content: TemplateChild<adw::ButtonContent>,
        #[template_child]
        pub reactions: TemplateChild<gtk::Box>,
        #[template_child]
        pub reply_entry: TemplateChild<gtk::Entry>,
        #[template_child]
        pub send_button: TemplateChild<gtk::Button>,
        pub groups: RefCell<Vec<Vec<StatusEntry>>>,
        pub group: Cell<usize>,
        pub index: Cell<usize>,
        pub shown: Cell<u64>,
        pub elapsed: Cell<Duration>,
        pub paused: Cell<u8>,
        pub muted: Cell<bool>,
        pub media: RefCell<Option<gtk::MediaFile>>,
        pub ticker: RefCell<Option<glib::SourceId>>,
        pub press: Cell<u64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for StatusViewer {
        const NAME: &'static str = "ConversationsStatusViewer";
        type Type = super::StatusViewer;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
            klass.add_binding(gdk::Key::Left, gdk::ModifierType::empty(), |viewer| {
                viewer.previous();
                glib::Propagation::Stop
            });
            klass.add_binding(gdk::Key::Right, gdk::ModifierType::empty(), |viewer| {
                viewer.next();
                glib::Propagation::Stop
            });
            klass.add_binding(gdk::Key::space, gdk::ModifierType::empty(), |viewer| {
                viewer.toggle_pause();
                glib::Propagation::Stop
            });
            klass.add_binding(gdk::Key::Escape, gdk::ModifierType::empty(), |viewer| {
                viewer.close();
                glib::Propagation::Stop
            });
            klass.add_binding(gdk::Key::m, gdk::ModifierType::empty(), |viewer| {
                viewer.toggle_mute();
                glib::Propagation::Stop
            });
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl StatusViewer {
        #[template_callback]
        fn on_previous_clicked(&self) {
            self.obj().previous();
        }

        #[template_callback]
        fn on_next_clicked(&self) {
            self.obj().next();
        }

        #[template_callback]
        fn on_save_clicked(&self) {
            self.obj().save();
        }

        #[template_callback]
        fn on_pause_clicked(&self) {
            self.obj().toggle_pause();
        }

        #[template_callback]
        fn on_mute_clicked(&self) {
            self.obj().toggle_mute();
        }

        #[template_callback]
        fn on_views_clicked(&self) {
            self.obj().show_views();
        }

        #[template_callback]
        fn on_reply_activated(&self) {
            let text = self.reply_entry.text().trim().to_owned();
            self.obj().reply(text);
        }
    }

    impl ObjectImpl for StatusViewer {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.build_reactions();
            obj.watch_stage();
            obj.watch_reply();
            obj.start_ticker();
        }
    }

    impl WidgetImpl for StatusViewer {
        fn map(&self) {
            self.parent_map();
            self.obj().start_ticker();
            self.obj().grab_focus();
        }

        fn unmap(&self) {
            self.obj().stop();
            self.parent_unmap();
        }
    }

    impl BinImpl for StatusViewer {}
}

glib::wrapper! {
    pub struct StatusViewer(ObjectSubclass<imp::StatusViewer>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl StatusViewer {
    fn start_ticker(&self) {
        let imp = self.imp();
        if imp.ticker.borrow().is_some() {
            return;
        }
        let ticker = glib::timeout_add_local(
            TICK,
            glib::clone!(
                #[weak(rename_to = viewer)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    viewer.tick();
                    glib::ControlFlow::Continue
                }
            ),
        );
        imp.ticker.replace(Some(ticker));
    }

    fn stop(&self) {
        if let Some(ticker) = self.imp().ticker.take() {
            ticker.remove();
        }
        self.stop_media();
    }

    fn close(&self) {
        self.stop();
        if let Some(window) = ConversationsApplication::instance().window() {
            window.close_detail(self.upcast_ref());
        }
    }

    pub fn new(statuses: Vec<StatusEntry>) -> Self {
        Self::for_people(vec![statuses], 0)
    }

    pub fn for_people(groups: Vec<Vec<StatusEntry>>, start: usize) -> Self {
        let viewer: Self = glib::Object::new();
        let groups: Vec<Vec<StatusEntry>> = groups.into_iter().filter(|group| !group.is_empty()).collect();
        let start = start.min(groups.len().saturating_sub(1));
        viewer.imp().groups.replace(groups);
        viewer.open_group(start);
        ConversationsApplication::instance().whatsapp().connect_closure(
            "statuses-changed",
            false,
            glib::closure_local!(
                #[watch]
                viewer,
                move |_: crate::integrations::WhatsApp| viewer.update_views()
            ),
        );
        viewer
    }

    fn current(&self) -> Option<StatusEntry> {
        let imp = self.imp();
        imp.groups.borrow().get(imp.group.get())?.get(imp.index.get()).cloned()
    }

    fn group_len(&self, group: usize) -> usize {
        self.imp().groups.borrow().get(group).map_or(0, Vec::len)
    }

    fn open_group(&self, group: usize) {
        let first = self
            .imp()
            .groups
            .borrow()
            .get(group)
            .map(|statuses| statuses.iter().position(|status| !status.viewed).unwrap_or(0));
        let Some(first) = first else {
            self.close();
            return;
        };
        self.imp().group.set(group);
        self.build_segments();
        self.show(first);
    }

    fn next(&self) {
        let imp = self.imp();
        let (group, index) = (imp.group.get(), imp.index.get());
        if index + 1 < self.group_len(group) {
            self.show(index + 1);
        } else if group + 1 < imp.groups.borrow().len() {
            imp.group.set(group + 1);
            self.build_segments();
            self.show(0);
        } else {
            self.close();
        }
    }

    fn previous(&self) {
        let imp = self.imp();
        let (group, index) = (imp.group.get(), imp.index.get());
        if index > 0 {
            self.show(index - 1);
        } else if group > 0 {
            imp.group.set(group - 1);
            self.build_segments();
            self.show(self.group_len(group - 1).saturating_sub(1));
        } else {
            self.show(0);
        }
    }

    fn build_segments(&self) {
        let imp = self.imp();
        while let Some(child) = imp.segments.first_child() {
            imp.segments.remove(&child);
        }
        for _ in 0..self.group_len(imp.group.get()) {
            let bar = gtk::ProgressBar::new();
            bar.add_css_class("status-segment");
            bar.set_hexpand(true);
            imp.segments.append(&bar);
        }
    }

    fn set_segments(&self, current: f64) {
        let imp = self.imp();
        let index = imp.index.get();
        let mut child = imp.segments.first_child();
        let mut position = 0;
        while let Some(bar) = child {
            if let Some(bar) = bar.downcast_ref::<gtk::ProgressBar>() {
                bar.set_fraction(match position.cmp(&index) {
                    std::cmp::Ordering::Less => 1.0,
                    std::cmp::Ordering::Equal => current.clamp(0.0, 1.0),
                    std::cmp::Ordering::Greater => 0.0,
                });
            }
            child = bar.next_sibling();
            position += 1;
        }
    }

    fn is_mine(&self, status: &StatusEntry) -> bool {
        let me = ConversationsApplication::instance().whatsapp().me_id();
        let user = |id: &str| id.split(['@', ':']).next().unwrap_or_default().to_owned();
        !me.is_empty() && user(&status.sender) == user(&me)
    }

    fn show(&self, index: usize) {
        let imp = self.imp();
        imp.index.set(index);
        let Some(status) = self.current() else {
            return;
        };
        let shown = imp.shown.get() + 1;
        imp.shown.set(shown);
        imp.elapsed.set(Duration::ZERO);
        imp.paused.set(imp.paused.get() & !(PAUSED_BY_HOLD | PAUSED_BY_LOADING));
        self.stop_media();
        self.set_segments(0.0);

        let client = ConversationsApplication::instance().whatsapp();
        let mine = self.is_mine(&status);
        let name = if mine {
            gettext("My Status")
        } else {
            status
                .sender_name
                .clone()
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| client.display_name(&status.sender))
        };
        imp.avatar.set_text(Some(&name));
        set_avatar_image(&imp.avatar, client.avatar(&status.sender).as_deref());
        imp.name_label.set_label(&name);
        let mut time = summary::day_and_time(status.timestamp);
        if status.deleted_by_sender {
            time = format!("{time} · {}", gettext("Deleted by sender"));
        }
        imp.time_label.set_label(&time);
        let (group, groups) = (imp.group.get(), imp.groups.borrow().len());
        imp.previous_button.set_visible(index > 0 || group > 0);
        imp.next_button.set_visible(index + 1 < self.group_len(group) || group + 1 < groups);
        imp.save_button.set_visible(status.media_path.as_deref().is_some_and(std::path::Path::is_file));
        imp.mute_button.set_visible(status.kind == StatusKind::Video && status.media_path.as_deref().is_some_and(std::path::Path::is_file));
        imp.reply_bar.set_visible(!mine);
        imp.views_button.set_visible(mine);
        self.update_views();
        imp.reply_entry.set_text("");

        let caption = status.text.clone().filter(|text| !text.is_empty() && status.kind != StatusKind::Text);
        imp.caption_label.set_visible(caption.is_some());
        imp.caption_label.set_label(&caption.unwrap_or_default());

        match (status.kind, status.media_path.clone()) {
            (StatusKind::Video, Some(path)) if path.is_file() => {
                let media = gtk::MediaFile::for_filename(&path);
                media.set_muted(imp.muted.get());
                media.connect_prepared_notify(glib::clone!(
                    #[weak(rename_to = viewer)]
                    self,
                    move |media| {
                        if viewer.imp().shown.get() == shown && media.is_prepared() {
                            viewer.resume(PAUSED_BY_LOADING);
                        }
                    }
                ));
                media.connect_error_notify(glib::clone!(
                    #[weak(rename_to = viewer)]
                    self,
                    move |media| {
                        if viewer.imp().shown.get() == shown && media.error().is_some() {
                            viewer.imp().text_label.set_label(&gettext("This video can’t be played"));
                            viewer.imp().stack.set_visible_child_name("text");
                            viewer.stop_media();
                            viewer.resume(PAUSED_BY_LOADING);
                        }
                    }
                ));
                imp.picture.set_paintable(Some(&media));
                imp.stack.set_visible_child_name("picture");
                imp.media.replace(Some(media.clone()));
                self.pause(PAUSED_BY_LOADING);
                if imp.paused.get() == PAUSED_BY_LOADING {
                    media.play();
                }
            }
            (StatusKind::Image, Some(path)) if path.is_file() => {
                imp.picture.set_paintable(gdk::Paintable::NONE);
                imp.stack.set_visible_child_name("loading");
                self.pause(PAUSED_BY_LOADING);
                glib::spawn_future_local(glib::clone!(
                    #[weak(rename_to = viewer)]
                    self,
                    async move {
                        let texture = images::load(path).await;
                        let imp = viewer.imp();
                        if imp.shown.get() != shown {
                            return;
                        }
                        match texture {
                            Some(texture) => {
                                imp.picture.set_paintable(Some(&crate::components::images::smooth(&texture)));
                                imp.stack.set_visible_child_name("picture");
                            }
                            None => {
                                imp.text_label.set_label(&gettext("This photo can’t be shown"));
                                imp.stack.set_visible_child_name("text");
                            }
                        }
                        viewer.resume(PAUSED_BY_LOADING);
                    }
                ));
            }
            (StatusKind::Text, _) => {
                imp.text_label.set_label(&status.text.clone().unwrap_or_default());
                imp.stack.set_visible_child_name("text");
            }
            _ => {
                imp.text_label.set_label(&gettext("This status has not downloaded yet"));
                imp.stack.set_visible_child_name("text");
            }
        }
        self.update_pause_button();
        client.view_status(&status);
        if let Some(group) = imp.groups.borrow_mut().get_mut(imp.group.get())
            && let Some(entry) = group.get_mut(index)
        {
            entry.viewed = true;
        }
    }

    fn tick(&self) {
        let imp = self.imp();
        if imp.paused.get() != 0 {
            return;
        }
        let media = imp.media.borrow().clone();
        let fraction = match media {
            Some(media) => {
                if media.is_ended() {
                    1.0
                } else if media.duration() > 0 {
                    media.timestamp() as f64 / media.duration() as f64
                } else {
                    0.0
                }
            }
            None => {
                let elapsed = imp.elapsed.get() + TICK;
                imp.elapsed.set(elapsed);
                elapsed.as_secs_f64() / SHOWN_FOR.as_secs_f64()
            }
        };
        self.set_segments(fraction);
        if fraction >= 1.0 {
            self.next();
        }
    }

    fn update_views(&self) {
        let Some(status) = self.current() else {
            return;
        };
        let count = ConversationsApplication::instance().whatsapp().extras().status_views(&status.id).len();
        let label = match count {
            0 => gettext("No Views Yet"),
            count => gettextrs::ngettext("{} View", "{} Views", count as u32).replace("{}", &count.to_string()),
        };
        self.imp().views_content.set_label(&label);
    }

    fn show_views(&self) {
        let Some(status) = self.current() else {
            return;
        };
        let client = ConversationsApplication::instance().whatsapp();
        let views = client.extras().status_views(&status.id);
        self.pause(PAUSED_BY_USER);
        let dialog = adw::Dialog::new();
        dialog.set_title(&gettext("Viewed By"));
        dialog.set_content_width(360);
        dialog.set_content_height(420);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        if views.is_empty() {
            let empty = adw::StatusPage::new();
            empty.set_icon_name(Some("view-reveal-symbolic"));
            empty.set_title(&gettext("No Views Yet"));
            empty.set_description(Some(&gettext("People who see this update appear here. Those who turned off read receipts are not shown.")));
            view.set_content(Some(&empty));
        } else {
            let list = gtk::ListBox::new();
            list.add_css_class("boxed-list");
            list.set_selection_mode(gtk::SelectionMode::None);
            for (viewer, at) in &views {
                let row = adw::ActionRow::new();
                let name = client.display_name(viewer);
                row.set_title(&glib::markup_escape_text(&name));
                row.set_subtitle(&summary::day_and_time(*at));
                let avatar = adw::Avatar::new(32, Some(&name), true);
                set_avatar_image(&avatar, client.avatar(viewer).as_deref());
                row.add_prefix(&avatar);
                list.append(&row);
            }
            let clamp = adw::Clamp::new();
            clamp.set_child(Some(&list));
            clamp.set_margin_top(12);
            clamp.set_margin_bottom(12);
            clamp.set_margin_start(12);
            clamp.set_margin_end(12);
            let scrolled = gtk::ScrolledWindow::new();
            scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
            scrolled.set_child(Some(&clamp));
            view.set_content(Some(&scrolled));
        }
        dialog.set_child(Some(&view));
        dialog.connect_closed(glib::clone!(
            #[weak(rename_to = viewer)]
            self,
            move |_| viewer.resume(PAUSED_BY_USER)
        ));
        dialog.present(Some(self));
    }

    fn pause(&self, reason: u8) {
        let imp = self.imp();
        imp.paused.set(imp.paused.get() | reason);
        if let Some(media) = imp.media.borrow().as_ref() {
            media.pause();
        }
        self.update_pause_button();
    }

    fn resume(&self, reason: u8) {
        let imp = self.imp();
        imp.paused.set(imp.paused.get() & !reason);
        if imp.paused.get() == 0
            && let Some(media) = imp.media.borrow().as_ref()
        {
            media.play();
        }
        self.update_pause_button();
    }

    fn toggle_pause(&self) {
        if self.imp().paused.get() & PAUSED_BY_USER != 0 {
            self.resume(PAUSED_BY_USER);
        } else {
            self.pause(PAUSED_BY_USER);
        }
    }

    fn update_pause_button(&self) {
        let imp = self.imp();
        let paused = imp.paused.get() & PAUSED_BY_USER != 0;
        imp.pause_button.set_icon_name(if paused {
            "media-playback-start-symbolic"
        } else {
            "media-playback-pause-symbolic"
        });
        imp.pause_button.set_tooltip_text(Some(&if paused { gettext("Play") } else { gettext("Pause") }));
    }

    fn toggle_mute(&self) {
        let imp = self.imp();
        let muted = !imp.muted.get();
        imp.muted.set(muted);
        if let Some(media) = imp.media.borrow().as_ref() {
            media.set_muted(muted);
        }
        imp.mute_button.set_icon_name(if muted {
            "audio-volume-muted-symbolic"
        } else {
            "audio-volume-high-symbolic"
        });
        imp.mute_button.set_tooltip_text(Some(&if muted { gettext("Unmute") } else { gettext("Mute") }));
    }

    fn stop_media(&self) {
        let Some(media) = self.imp().media.take() else {
            return;
        };
        media.set_muted(true);
        media.pause();
        self.imp().picture.set_paintable(gdk::Paintable::NONE);
        retire(media);
    }

    fn watch_stage(&self) {
        let imp = self.imp();
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = viewer)]
            self,
            move |_, _, _, _| {
                let press = viewer.imp().press.get() + 1;
                viewer.imp().press.set(press);
                glib::timeout_add_local_once(
                    HOLD_AFTER,
                    glib::clone!(
                        #[weak]
                        viewer,
                        move || {
                            if viewer.imp().press.get() == press {
                                viewer.pause(PAUSED_BY_HOLD);
                            }
                        }
                    ),
                );
            }
        ));
        click.connect_released(glib::clone!(
            #[weak(rename_to = viewer)]
            self,
            move |gesture, _, x, _| {
                let imp = viewer.imp();
                imp.press.set(imp.press.get() + 1);
                if imp.paused.get() & PAUSED_BY_HOLD != 0 {
                    viewer.resume(PAUSED_BY_HOLD);
                    return;
                }
                let width = gesture.widget().map_or(0, |widget| widget.width());
                if x < f64::from(width) * 0.3 {
                    viewer.previous();
                } else {
                    viewer.next();
                }
            }
        ));
        click.connect_cancel(glib::clone!(
            #[weak(rename_to = viewer)]
            self,
            move |_, _| {
                let imp = viewer.imp();
                imp.press.set(imp.press.get() + 1);
                viewer.resume(PAUSED_BY_HOLD);
            }
        ));
        imp.stage.add_controller(click);
    }

    fn watch_reply(&self) {
        let imp = self.imp();
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(glib::clone!(
            #[weak(rename_to = viewer)]
            self,
            move |_| viewer.pause(PAUSED_BY_TYPING)
        ));
        focus.connect_leave(glib::clone!(
            #[weak(rename_to = viewer)]
            self,
            move |_| viewer.resume(PAUSED_BY_TYPING)
        ));
        imp.reply_entry.add_controller(focus);
        imp.reply_entry.connect_changed(glib::clone!(
            #[weak(rename_to = viewer)]
            self,
            move |entry| viewer.imp().send_button.set_sensitive(!entry.text().trim().is_empty())
        ));
    }

    fn build_reactions(&self) {
        for emoji in QUICK_REACTIONS {
            let button = gtk::Button::with_label(emoji);
            button.add_css_class("flat");
            button.add_css_class("title-3");
            button.set_tooltip_text(Some(&gettext("React with {}").replace("{}", emoji)));
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = viewer)]
                self,
                move |_| viewer.reply(emoji.to_owned())
            ));
            self.imp().reactions.append(&button);
        }
    }

    fn reply(&self, text: String) {
        let Some(status) = self.current() else {
            return;
        };
        if text.is_empty() || self.is_mine(&status) {
            return;
        }
        ConversationsApplication::instance().whatsapp().send(Command::ReplyToStatus {
            status: Box::new(status),
            text,
        });
        let imp = self.imp();
        imp.reply_entry.set_text("");
        self.grab_focus();
        imp.toasts.add_toast(adw::Toast::new(&gettext("Reply sent")));
        self.resume(PAUSED_BY_TYPING);
    }

    fn save(&self) {
        let Some(source) = self.current().and_then(|status| status.media_path) else {
            return;
        };
        self.pause(PAUSED_BY_USER);
        let dialog = gtk::FileDialog::new();
        if let Some(name) = source.file_name() {
            dialog.set_initial_name(Some(&name.to_string_lossy()));
        }
        dialog.save(
            self.root().and_downcast_ref::<gtk::Window>(),
            gio::Cancellable::NONE,
            move |result| {
                if let Ok(target) = result {
                    let source = gio::File::for_path(&source);
                    if let Err(error) = source.copy(&target, gio::FileCopyFlags::OVERWRITE, gio::Cancellable::NONE, None) {
                        log::warn!("could not save the status: {error}");
                    }
                }
            },
        );
    }
}
