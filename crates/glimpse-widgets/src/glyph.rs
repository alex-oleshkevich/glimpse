use gtk4::{gdk, glib, graphene, gsk, prelude::*, subclass::prelude::*};

mod imp {
    use super::*;
    use std::cell::OnceCell;

    #[derive(Debug, Default)]
    pub struct Glyph {
        pub texture: OnceCell<gdk::Texture>,
    }

    impl Glyph {
        fn paint(&self, snapshot: &gdk::Snapshot, width: f64, height: f64, colors: &[gdk::RGBA]) {
            let (Some(texture), Some(color), Some(snapshot)) = (
                self.texture.get(),
                colors.first(),
                snapshot.downcast_ref::<gtk4::Snapshot>(),
            ) else {
                return;
            };
            let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            snapshot.push_mask(gsk::MaskMode::Alpha);
            snapshot.append_texture(texture, &bounds);
            snapshot.pop();
            snapshot.append_color(color, &bounds);
            snapshot.pop();
        }

        fn size(&self, size: fn(&gdk::Texture) -> i32) -> i32 {
            self.texture.get().map_or(0, size)
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Glyph {
        const NAME: &'static str = "Glyph";
        type Type = super::Glyph;
        type Interfaces = (gdk::Paintable, gtk4::SymbolicPaintable);
    }

    impl ObjectImpl for Glyph {}

    impl PaintableImpl for Glyph {
        fn flags(&self) -> gdk::PaintableFlags {
            gdk::PaintableFlags::STATIC_SIZE | gdk::PaintableFlags::STATIC_CONTENTS
        }

        fn intrinsic_width(&self) -> i32 {
            self.size(|texture| texture.width())
        }

        fn intrinsic_height(&self) -> i32 {
            self.size(|texture| texture.height())
        }

        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            if let Some(texture) = self.texture.get() {
                texture.snapshot(snapshot, width, height);
            }
        }
    }

    impl SymbolicPaintableImpl for Glyph {
        fn snapshot_symbolic(
            &self,
            snapshot: &gdk::Snapshot,
            width: f64,
            height: f64,
            colors: &[gdk::RGBA],
        ) {
            self.paint(snapshot, width, height, colors);
        }

        fn snapshot_with_weight(
            &self,
            snapshot: &gdk::Snapshot,
            width: f64,
            height: f64,
            colors: &[gdk::RGBA],
            _weight: f64,
        ) {
            self.paint(snapshot, width, height, colors);
        }
    }
}

glib::wrapper! {
    pub struct Glyph(ObjectSubclass<imp::Glyph>)
        @implements gdk::Paintable, gtk4::SymbolicPaintable;
}

impl Glyph {
    pub fn new(texture: gdk::Texture) -> Self {
        let glyph: Self = glib::Object::new();
        let _ = glyph.imp().texture.set(texture);
        glyph
    }
}
