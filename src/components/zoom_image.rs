use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

const ZOOM_FACTOR_BUTTON: f64 = 1.5;
const ZOOM_FACTOR_SCROLL_WHEEL: f64 = 1.3;
const ZOOM_FACTOR_SCROLL_SURFACE: f64 = 1.005;
const ZOOM_FACTOR_DOUBLE_CLICK: f64 = 2.5;
const MAX_ZOOM: f64 = 20.0;
const ZOOM_ANIMATION_MS: u32 = 200;

mod imp {
    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::ZoomImage)]
    pub struct ZoomImage {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub sharp: RefCell<Option<(i32, i32, gdk::Texture)>>,
        pub pending: Cell<Option<(i32, i32)>>,
        #[property(get)]
        pub zoom: Cell<f64>,
        #[property(get)]
        pub best_fit: Cell<bool>,
        pub quarter_turns: Cell<u32>,
        pub angle: Cell<f64>,
        pub turning: RefCell<Option<adw::TimedAnimation>>,
        pub pointer: Cell<Option<(f64, f64)>>,
        pub drag_last: Cell<Option<(f64, f64)>>,
        pub pinch_start: Cell<f64>,
        pub animation: RefCell<Option<adw::TimedAnimation>>,
        #[property(override_interface = gtk::Scrollable, get, set = Self::set_hadjustment, nullable)]
        pub hadjustment: RefCell<Option<gtk::Adjustment>>,
        #[property(override_interface = gtk::Scrollable, get, set = Self::set_vadjustment, nullable)]
        pub vadjustment: RefCell<Option<gtk::Adjustment>>,
        #[property(override_interface = gtk::Scrollable, get, set, builder(gtk::ScrollablePolicy::Minimum))]
        pub hscroll_policy: Cell<gtk::ScrollablePolicy>,
        #[property(override_interface = gtk::Scrollable, get, set, builder(gtk::ScrollablePolicy::Minimum))]
        pub vscroll_policy: Cell<gtk::ScrollablePolicy>,
    }

    impl Default for ZoomImage {
        fn default() -> Self {
            Self {
                texture: RefCell::default(),
                sharp: RefCell::default(),
                pending: Cell::default(),
                zoom: Cell::new(1.0),
                best_fit: Cell::new(true),
                quarter_turns: Cell::default(),
                angle: Cell::default(),
                turning: RefCell::default(),
                pointer: Cell::default(),
                drag_last: Cell::default(),
                pinch_start: Cell::new(1.0),
                animation: RefCell::default(),
                hadjustment: RefCell::default(),
                vadjustment: RefCell::default(),
                hscroll_policy: Cell::new(gtk::ScrollablePolicy::Minimum),
                vscroll_policy: Cell::new(gtk::ScrollablePolicy::Minimum),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ZoomImage {
        const NAME: &'static str = "ConversationsZoomImage";
        type Type = super::ZoomImage;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable,);

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("zoomimage");
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for ZoomImage {
        fn constructed(&self) {
            self.parent_constructed();
            self.zoom.set(1.0);
            self.best_fit.set(true);
            self.obj().connect_input();
        }
    }

    impl WidgetImpl for ZoomImage {
        fn measure(&self, _orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, _width: i32, _height: i32, _baseline: i32) {
            let obj = self.obj();
            if self.best_fit.get() {
                self.zoom.set(obj.best_fit_zoom());
                obj.notify_zoom();
            }
            obj.configure_adjustments();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let Some(texture) = self.texture.borrow().clone() else {
                return;
            };
            let (width, height) = (obj.width() as f64, obj.height() as f64);
            let (shown_width, shown_height) = obj.shown_size();
            let x = if shown_width < width { (width - shown_width) / 2.0 } else { -obj.hvalue() };
            let y = if shown_height < height { (height - shown_height) / 2.0 } else { -obj.vvalue() };
            let scale = obj.logical_zoom();
            let (picture_width, picture_height) = (texture.width() as f64 * scale, texture.height() as f64 * scale);
            let device_zoom = scale * f64::from(obj.scale_factor());
            let filter = if device_zoom < 1.0 {
                gsk::ScalingFilter::Trilinear
            } else {
                gsk::ScalingFilter::Nearest
            };
            snapshot.save();
            snapshot.translate(&graphene::Point::new(x.round() as f32, y.round() as f32));
            snapshot.translate(&graphene::Point::new((shown_width / 2.0) as f32, (shown_height / 2.0) as f32));
            snapshot.rotate(self.angle.get() as f32);
            snapshot.translate(&graphene::Point::new((-picture_width / 2.0) as f32, (-picture_height / 2.0) as f32));
            let bounds = graphene::Rect::new(0.0, 0.0, picture_width as f32, picture_height as f32);
            let target = (
                (picture_width * f64::from(obj.scale_factor())).round() as i32,
                (picture_height * f64::from(obj.scale_factor())).round() as i32,
            );
            let sharp = self.sharp.borrow().as_ref().filter(|(w, h, _)| (*w, *h) == target).map(|(_, _, sharp)| sharp.clone());
            match sharp {
                Some(sharp) if device_zoom < 1.0 => snapshot.append_scaled_texture(&sharp, gsk::ScalingFilter::Linear, &bounds),
                _ => {
                    snapshot.append_scaled_texture(&texture, filter, &bounds);
                    if device_zoom < 1.0 && self.best_fit.get() && target.0 > 0 && target.1 > 0 && self.pending.get() != Some(target) {
                        self.pending.set(Some(target));
                        let image = obj.downgrade();
                        super::super::images::resample(texture.clone(), target, move |sharp| {
                            if let Some(image) = image.upgrade() {
                                image.imp().sharp.replace(Some((target.0, target.1, sharp)));
                                image.queue_draw();
                            }
                        });
                    }
                }
            }
            snapshot.restore();
        }
    }

    impl ScrollableImpl for ZoomImage {}

    impl ZoomImage {
        fn set_hadjustment(&self, adjustment: Option<gtk::Adjustment>) {
            self.watch_adjustment(adjustment.as_ref());
            self.hadjustment.replace(adjustment);
            self.obj().configure_adjustments();
        }

        fn set_vadjustment(&self, adjustment: Option<gtk::Adjustment>) {
            self.watch_adjustment(adjustment.as_ref());
            self.vadjustment.replace(adjustment);
            self.obj().configure_adjustments();
        }

        fn watch_adjustment(&self, adjustment: Option<&gtk::Adjustment>) {
            if let Some(adjustment) = adjustment {
                adjustment.connect_value_changed(glib::clone!(
                    #[weak(rename_to = image)]
                    self.obj(),
                    move |_| image.queue_draw()
                ));
            }
        }
    }
}

glib::wrapper! {
    pub struct ZoomImage(ObjectSubclass<imp::ZoomImage>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

impl Default for ZoomImage {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl ZoomImage {
    pub fn set_texture(&self, texture: Option<&gdk::Texture>) {
        let imp = self.imp();
        imp.texture.replace(texture.cloned());
        imp.sharp.replace(None);
        imp.pending.set(None);
        imp.quarter_turns.set(0);
        imp.angle.set(0.0);
        self.set_best_fit(true);
        imp.zoom.set(self.best_fit_zoom());
        self.notify_zoom();
        self.configure_adjustments();
        self.queue_draw();
    }

    pub fn texture(&self) -> Option<gdk::Texture> {
        self.imp().texture.borrow().clone()
    }

    pub fn zoom_in(&self) {
        self.zoom_to(self.zoom() * ZOOM_FACTOR_BUTTON, None);
    }

    pub fn zoom_out(&self) {
        self.zoom_to(self.zoom() / ZOOM_FACTOR_BUTTON, None);
    }

    pub fn zoom_best_fit(&self) {
        self.zoom_to(self.best_fit_zoom(), None);
    }

    pub fn zoom_original(&self) {
        self.zoom_to(1.0, None);
    }

    pub fn rotate(&self, quarters: i32) {
        let imp = self.imp();
        imp.quarter_turns.set((imp.quarter_turns.get() as i32 + quarters).rem_euclid(4) as u32);
        if let Some(turning) = imp.turning.take() {
            turning.skip();
        }
        let from = imp.angle.get();
        let to = from + 90.0 * quarters as f64;
        let target = adw::CallbackAnimationTarget::new(glib::clone!(
            #[weak(rename_to = image)]
            self,
            move |value| {
                image.imp().angle.set(value);
                image.queue_draw();
            }
        ));
        let turning = adw::TimedAnimation::new(self, from, to, ZOOM_ANIMATION_MS, target);
        turning.set_easing(adw::Easing::EaseOutCubic);
        turning.play();
        imp.turning.replace(Some(turning));
        if self.best_fit() {
            imp.zoom.set(self.best_fit_zoom());
            self.notify_zoom();
        }
        self.configure_adjustments();
        self.queue_draw();
    }

    fn set_best_fit(&self, best_fit: bool) {
        if self.imp().best_fit.replace(best_fit) != best_fit {
            self.notify_best_fit();
        }
    }

    fn turned_size(&self) -> (f64, f64) {
        let Some(texture) = self.texture() else {
            return (1.0, 1.0);
        };
        let (width, height) = (texture.width() as f64, texture.height() as f64);
        if self.imp().quarter_turns.get() % 2 == 1 { (height, width) } else { (width, height) }
    }

    fn logical_zoom(&self) -> f64 {
        self.imp().zoom.get() / self.scale_factor().max(1) as f64
    }

    fn shown_size(&self) -> (f64, f64) {
        let (width, height) = self.turned_size();
        let zoom = self.logical_zoom();
        (width * zoom, height * zoom)
    }

    fn best_fit_zoom(&self) -> f64 {
        let (width, height) = self.turned_size();
        let scale = self.scale_factor().max(1) as f64;
        let (room_width, room_height) = (self.width().max(1) as f64 * scale, self.height().max(1) as f64 * scale);
        (room_width / width).min(room_height / height).min(1.0)
    }

    fn hvalue(&self) -> f64 {
        self.hadjustment().map_or(0.0, |adjustment| adjustment.value())
    }

    fn vvalue(&self) -> f64 {
        self.vadjustment().map_or(0.0, |adjustment| adjustment.value())
    }

    fn configure_adjustments(&self) {
        let (shown_width, shown_height) = self.shown_size();
        let (width, height) = (self.width() as f64, self.height() as f64);
        for (adjustment, content, room) in [(self.hadjustment(), shown_width, width), (self.vadjustment(), shown_height, height)] {
            if let Some(adjustment) = adjustment {
                let page = room.min(content);
                adjustment.configure(
                    adjustment.value().clamp(0.0, (content - page).max(0.0)),
                    0.0,
                    content,
                    room * 0.1,
                    room * 0.9,
                    page,
                );
            }
        }
    }

    fn is_scrollable(&self) -> bool {
        let (shown_width, shown_height) = self.shown_size();
        shown_width > self.width() as f64 + 0.5 || shown_height > self.height() as f64 + 0.5
    }

    fn set_zoom_aiming(&self, zoom: f64, aim: Option<(f64, f64)>) {
        let imp = self.imp();
        let (width, height) = (self.width() as f64, self.height() as f64);
        let (aim_x, aim_y) = aim.unwrap_or((width / 2.0, height / 2.0));
        let (old_width, old_height) = self.shown_size();
        let offset = |shown: f64, room: f64| if shown < room { (room - shown) / 2.0 } else { 0.0 };
        let fraction_x = (self.hvalue() + aim_x - offset(old_width, width)) / old_width.max(1.0);
        let fraction_y = (self.vvalue() + aim_y - offset(old_height, height)) / old_height.max(1.0);
        imp.zoom.set(zoom);
        self.notify_zoom();
        self.configure_adjustments();
        let (new_width, new_height) = self.shown_size();
        if let Some(adjustment) = self.hadjustment() {
            adjustment.set_value(fraction_x * new_width - (aim_x - offset(new_width, width)));
        }
        if let Some(adjustment) = self.vadjustment() {
            adjustment.set_value(fraction_y * new_height - (aim_y - offset(new_height, height)));
        }
        self.queue_draw();
    }

    fn zoom_to(&self, target: f64, aim: Option<(f64, f64)>) {
        let imp = self.imp();
        if self.texture().is_none() {
            return;
        }
        let fit = self.best_fit_zoom();
        let target = target.clamp(fit.min(1.0), MAX_ZOOM.max(fit));
        self.set_best_fit((target - fit).abs() < 1e-6);
        if let Some(animation) = imp.animation.take() {
            animation.skip();
        }
        let start = self.zoom();
        let target_widget = adw::CallbackAnimationTarget::new(glib::clone!(
            #[weak(rename_to = image)]
            self,
            move |value| image.set_zoom_aiming(start + (target - start) * value, aim)
        ));
        let animation = adw::TimedAnimation::new(self, 0.0, 1.0, ZOOM_ANIMATION_MS, target_widget);
        animation.set_easing(adw::Easing::EaseOutCubic);
        animation.play();
        imp.animation.replace(Some(animation));
    }

    fn connect_input(&self) {
        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[weak(rename_to = image)]
            self,
            move |_, x, y| image.imp().pointer.set(Some((x, y)))
        ));
        motion.connect_leave(glib::clone!(
            #[weak(rename_to = image)]
            self,
            move |_| image.imp().pointer.set(None)
        ));
        self.add_controller(motion);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        scroll.connect_scroll(glib::clone!(
            #[weak(rename_to = image)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |controller, _, dy| {
                let state = controller.current_event_state();
                let touchpad = controller.current_event_device().map(|device| device.source()) == Some(gdk::InputSource::Touchpad);
                let control = state.contains(gdk::ModifierType::CONTROL_MASK);
                if (touchpad && !control) || (!touchpad && state.contains(gdk::ModifierType::SHIFT_MASK)) {
                    return glib::Propagation::Proceed;
                }
                let aim = image.imp().pointer.get();
                match controller.unit() {
                    gdk::ScrollUnit::Wheel => image.zoom_to(image.zoom() * (-dy * ZOOM_FACTOR_SCROLL_WHEEL.ln()).exp(), aim),
                    _ => {
                        let fit = image.best_fit_zoom();
                        let zoom = (image.zoom() * (-dy * ZOOM_FACTOR_SCROLL_SURFACE.ln()).exp()).clamp(fit.min(1.0), MAX_ZOOM);
                        image.set_best_fit((zoom - fit).abs() < 1e-6);
                        image.set_zoom_aiming(zoom, aim);
                    }
                }
                glib::Propagation::Stop
            }
        ));
        self.add_controller(scroll);

        let pinch = gtk::GestureZoom::new();
        pinch.connect_begin(glib::clone!(
            #[weak(rename_to = image)]
            self,
            move |_, _| image.imp().pinch_start.set(image.zoom())
        ));
        pinch.connect_scale_changed(glib::clone!(
            #[weak(rename_to = image)]
            self,
            move |gesture, scale| {
                let zoom = (image.imp().pinch_start.get() * scale).clamp(image.best_fit_zoom() / 2.0, MAX_ZOOM);
                image.set_best_fit(false);
                image.set_zoom_aiming(zoom, gesture.bounding_box_center());
            }
        ));
        pinch.connect_end(glib::clone!(
            #[weak(rename_to = image)]
            self,
            move |_, _| {
                if image.zoom() <= image.best_fit_zoom() {
                    image.zoom_best_fit();
                }
            }
        ));
        self.add_controller(pinch);

        let drag = gtk::GestureDrag::builder().button(0).build();
        drag.connect_drag_begin(glib::clone!(
            #[weak(rename_to = image)]
            self,
            move |gesture, _, _| {
                let touch = gesture.device().map(|device| device.source()) == Some(gdk::InputSource::Touchscreen);
                if ![1, 2].contains(&gesture.current_button()) || touch || !image.is_scrollable() {
                    gesture.set_state(gtk::EventSequenceState::Denied);
                    return;
                }
                image.set_cursor_from_name(Some("grabbing"));
                image.imp().drag_last.set(Some((0.0, 0.0)));
            }
        ));
        drag.connect_drag_update(glib::clone!(
            #[weak(rename_to = image)]
            self,
            move |_, x, y| {
                if let Some((last_x, last_y)) = image.imp().drag_last.get() {
                    if let Some(adjustment) = image.hadjustment() {
                        adjustment.set_value(adjustment.value() - (x - last_x));
                    }
                    if let Some(adjustment) = image.vadjustment() {
                        adjustment.set_value(adjustment.value() - (y - last_y));
                    }
                }
                image.imp().drag_last.set(Some((x, y)));
            }
        ));
        drag.connect_drag_end(glib::clone!(
            #[weak(rename_to = image)]
            self,
            move |_, _, _| {
                image.set_cursor(None);
                image.imp().drag_last.set(None);
            }
        ));
        self.add_controller(drag);

        let double = gtk::GestureClick::builder().button(1).build();
        double.connect_pressed(glib::clone!(
            #[weak(rename_to = image)]
            self,
            move |gesture, presses, x, y| {
                if presses != 2 {
                    return;
                }
                gesture.set_state(gtk::EventSequenceState::Claimed);
                if image.best_fit() {
                    image.zoom_to(image.best_fit_zoom() * ZOOM_FACTOR_DOUBLE_CLICK, Some((x, y)));
                } else {
                    image.zoom_best_fit();
                }
            }
        ));
        self.add_controller(double);
    }
}
