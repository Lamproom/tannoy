//! `Cover`: a fixed-size square that shows an image cropped to fill it
//! (a 16:9 video thumbnail loses its sides, as album art would), with
//! rounded corners. `gtk::Picture` sizes itself from the image instead.

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gdk_pixbuf, glib, graphene, gsk};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::Path;

/// Logical square side length of the cover art widget.
pub const COVER_SIZE: i32 = 112;
/// Maximum number of decoded cover textures held in memory while open.
pub const COVER_CACHE_CAP: usize = 8;

/// Target decode size in device pixels, capped at `ceil(logical * scale)`.
pub fn target_px(logical: i32, scale: f64) -> i32 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    ((logical.max(1) as f64) * scale).ceil() as i32
}

/// Fits `(src_w, src_h)` within `target x target` preserving aspect ratio,
/// without upscaling smaller images.
pub fn fit_within(src_w: i32, src_h: i32, target: i32) -> (i32, i32) {
    let target = target.max(1);
    if src_w <= 0 || src_h <= 0 {
        return (target, target);
    }
    if src_w <= target && src_h <= target {
        return (src_w, src_h);
    }
    let scale = (target as f64 / src_w as f64).min(target as f64 / src_h as f64);
    let w = ((src_w as f64) * scale).floor().clamp(1.0, target as f64) as i32;
    let h = ((src_h as f64) * scale).floor().clamp(1.0, target as f64) as i32;
    (w, h)
}

/// Bounded LRU cache for decoded covers.
pub struct CoverCache<K, V> {
    cap: usize,
    entries: VecDeque<(K, V)>,
}

impl<K: PartialEq, V: Clone> CoverCache<K, V> {
    pub fn new(cap: usize) -> Self {
        Self {
            cap,
            entries: VecDeque::with_capacity(cap),
        }
    }

    pub fn get(&mut self, key: &K) -> Option<V> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(pos)?;
        let val = entry.1.clone();
        self.entries.push_back(entry);
        Some(val)
    }

    pub fn insert(&mut self, key: K, val: V) {
        if self.cap == 0 {
            return;
        }
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        }
        self.entries.push_back((key, val));
        while self.entries.len() > self.cap {
            self.entries.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Raw pixels decoded off the GTK main thread, ready to wrap in a
/// [`gdk::MemoryTexture`].
pub struct DecodedCover {
    width: i32,
    height: i32,
    stride: usize,
    has_alpha: bool,
    bytes: glib::Bytes,
}

impl DecodedCover {
    pub fn into_texture(self) -> gdk::Texture {
        let format = if self.has_alpha {
            gdk::MemoryFormat::R8g8b8a8
        } else {
            gdk::MemoryFormat::R8g8b8
        };
        gdk::MemoryTexture::new(self.width, self.height, format, &self.bytes, self.stride).upcast()
    }
}

/// Decodes and downscales `path` off the main thread so both dimensions stay
/// at or below `target`.
pub fn decode_file(path: &Path, target: i32) -> Option<DecodedCover> {
    let target = target.max(1);
    let pixbuf = match gdk_pixbuf::Pixbuf::file_info(path) {
        Some((_, src_w, src_h)) if src_w > 0 && src_h > 0 => {
            if src_w <= target && src_h <= target {
                gdk_pixbuf::Pixbuf::from_file(path).ok()?
            } else {
                let (w, h) = fit_within(src_w, src_h, target);
                gdk_pixbuf::Pixbuf::from_file_at_scale(path, w, h, true).ok()?
            }
        }
        _ => gdk_pixbuf::Pixbuf::from_file_at_size(path, target, target).ok()?,
    };
    let (width, height) = (pixbuf.width(), pixbuf.height());
    let has_alpha = pixbuf.has_alpha();
    let expected_channels = if has_alpha { 4 } else { 3 };
    if width <= 0
        || height <= 0
        || pixbuf.colorspace() != gdk_pixbuf::Colorspace::Rgb
        || pixbuf.bits_per_sample() != 8
        || pixbuf.n_channels() != expected_channels
    {
        return None;
    }
    let stride = usize::try_from(pixbuf.rowstride()).ok()?;
    let bytes = pixbuf.read_pixel_bytes();
    Some(DecodedCover {
        width,
        height,
        stride,
        has_alpha,
        bytes,
    })
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Cover {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub size: Cell<i32>,
        pub radius: Cell<f32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Cover {
        const NAME: &'static str = "TnCover";
        type Type = super::Cover;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Cover {}

    impl WidgetImpl for Cover {
        fn measure(&self, _o: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let s = self.size.get();
            (s, s, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            let Some(tex) = self.texture.borrow().clone() else {
                return;
            };
            let (tw, th) = (tex.width() as f32, tex.height() as f32);
            if tw <= 0.0 || th <= 0.0 || w <= 0.0 || h <= 0.0 {
                return;
            }
            // Cover: scale until both sides fill, then center.
            let scale = (w / tw).max(h / th);
            let (dw, dh) = (tw * scale, th * scale);
            let rect = graphene::Rect::new(0.0, 0.0, w, h);
            let r = self.radius.get();
            let corner = graphene::Size::new(r, r);
            snapshot
                .push_rounded_clip(&gsk::RoundedRect::new(rect, corner, corner, corner, corner));
            snapshot.append_texture(
                &tex,
                &graphene::Rect::new((w - dw) / 2.0, (h - dh) / 2.0, dw, dh),
            );
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct Cover(ObjectSubclass<imp::Cover>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Cover {
    pub fn new(size: i32, radius: f32) -> Cover {
        let c: Cover = glib::Object::new();
        c.imp().size.set(size);
        c.imp().radius.set(radius);
        c
    }

    /// Current fractional scale factor of the widget's surface, falling back
    /// to integer `scale_factor` before realization.
    pub fn scale(&self) -> f64 {
        self.native()
            .and_then(|n| n.surface())
            .map(|s| s.scale())
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or_else(|| self.scale_factor().max(1) as f64)
    }

    /// Target decode dimension in device pixels for this cover widget.
    pub fn target_px(&self) -> i32 {
        target_px(self.imp().size.get(), self.scale())
    }

    /// Shows an already decoded texture (or clears it when `None`).
    pub fn set_texture(&self, texture: Option<gdk::Texture>) {
        *self.imp().texture.borrow_mut() = texture;
        self.queue_draw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_px_caps_at_ceil_logical_times_scale() {
        assert_eq!(target_px(112, 1.0), 112);
        assert_eq!(target_px(112, 1.25), 140);
        assert_eq!(target_px(112, 1.5), 168);
        assert_eq!(target_px(112, 1.3), 146);
        assert_eq!(target_px(112, 2.0), 224);
        assert_eq!(target_px(112, 0.0), 112);
        assert_eq!(target_px(112, -2.0), 112);
        assert_eq!(target_px(112, f64::NAN), 112);
    }

    #[test]
    fn fit_within_downscales_without_upscaling() {
        assert_eq!(fit_within(1000, 1000, 112), (112, 112));
        assert_eq!(fit_within(1920, 1080, 112), (112, 63));
        assert_eq!(fit_within(1080, 1920, 112), (63, 112));
        assert_eq!(fit_within(48, 32, 112), (48, 32));
        assert_eq!(fit_within(1, 1, 112), (1, 1));
    }

    #[test]
    fn cover_cache_evicts_lru_and_clears() {
        let mut cache = CoverCache::new(2);
        cache.insert(("a", 112), 1);
        cache.insert(("b", 112), 2);
        // Touch "a" so "b" is evicted next.
        assert_eq!(cache.get(&("a", 112)), Some(1));
        cache.insert(("c", 112), 3);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get(&("b", 112)), None);
        assert_eq!(cache.get(&("a", 112)), Some(1));
        assert_eq!(cache.get(&("c", 112)), Some(3));
        cache.clear();
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.get(&("a", 112)), None);
    }
}
