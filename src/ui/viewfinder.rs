// SPDX-License-Identifier: GPL-3.0-only
//! The viewfinder picture (the TextureView): the camera's frames turned upright, cropped for the
//! zoom and filling the widget, with the focus peaking mask drawn the same way on top.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Viewfinder {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub peaking: RefCell<Option<gdk::Texture>>,
        /// Degrees clockwise the frames are turned to stand upright.
        pub rotation: Cell<i32>,
        pub zoom: Cell<f32>,
        /// Show the whole frame (letterboxed) instead of filling the widget.
        pub fit: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Viewfinder {
        const NAME: &'static str = "CameraCtrlViewfinder";
        type Type = super::Viewfinder;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Viewfinder {
        fn constructed(&self) {
            self.parent_constructed();
            self.zoom.set(1.0);
            self.obj().set_overflow(gtk::Overflow::Hidden);
        }
    }

    impl WidgetImpl for Viewfinder {
        fn snapshot(&self, s: &gtk::Snapshot) {
            let obj = self.obj();
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            s.append_color(&gdk::RGBA::BLACK, &graphene::Rect::new(0.0, 0.0, w, h));
            let Some(t) = self.texture.borrow().clone() else { return };
            let rot = self.rotation.get().rem_euclid(360);
            let (tw, th) = (t.width() as f32, t.height() as f32);
            let (rw, rh) = if rot % 180 == 90 { (th, tw) } else { (tw, th) };
            let scale = if self.fit.get() { (w / rw).min(h / rh) } else { (w / rw).max(h / rh) } * self.zoom.get().max(1.0);
            s.push_clip(&graphene::Rect::new(0.0, 0.0, w, h));
            s.save();
            s.translate(&graphene::Point::new(w / 2.0, h / 2.0));
            s.rotate(rot as f32);
            s.scale(scale, scale);
            let rect = graphene::Rect::new(-tw / 2.0, -th / 2.0, tw, th);
            s.append_texture(&t, &rect);
            if let Some(p) = self.peaking.borrow().as_ref() {
                s.append_scaled_texture(p, gsk_filter(), &rect);
            }
            s.restore();
            s.pop();
        }

        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let _ = orientation;
            (32, 320, -1, -1)
        }
    }

    fn gsk_filter() -> gtk::gsk::ScalingFilter {
        gtk::gsk::ScalingFilter::Nearest
    }
}

glib::wrapper! {
    pub struct Viewfinder(ObjectSubclass<imp::Viewfinder>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Viewfinder {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Viewfinder {
    pub fn set_texture(&self, t: Option<gdk::Texture>) {
        self.imp().texture.replace(t);
        self.queue_draw();
    }
    pub fn set_peaking(&self, t: Option<gdk::Texture>) {
        self.imp().peaking.replace(t);
        self.queue_draw();
    }
    pub fn set_rotation(&self, deg: i32) {
        if self.imp().rotation.get() != deg {
            self.imp().rotation.set(deg);
            self.queue_draw();
        }
    }
    pub fn set_zoom(&self, z: f32) {
        self.imp().zoom.set(z);
        self.queue_draw();
    }
    pub fn set_fit(&self, on: bool) {
        self.imp().fit.set(on);
        self.queue_draw();
    }
    pub fn has_frame(&self) -> bool {
        self.imp().texture.borrow().is_some()
    }
}

struct FrameBytes(std::sync::Arc<crate::camera::frames::Rgbx>);

impl AsRef<[u8]> for FrameBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0.data
    }
}

/// A texture of an RGBX frame (sharing its memory).
pub fn texture(f: &std::sync::Arc<crate::camera::frames::Rgbx>) -> gdk::Texture {
    let bytes = glib::Bytes::from_owned(FrameBytes(f.clone()));
    gdk::MemoryTexture::new(f.w as i32, f.h as i32, gdk::MemoryFormat::R8g8b8x8, &bytes, (f.w * 4) as usize).upcast()
}

/// A texture of RGBA pixels (the peaking mask).
pub fn rgba_texture(data: Vec<u8>, w: u32, h: u32) -> gdk::Texture {
    let bytes = glib::Bytes::from_owned(data);
    gdk::MemoryTexture::new(w as i32, h as i32, gdk::MemoryFormat::R8g8b8a8, &bytes, (w * 4) as usize).upcast()
}
