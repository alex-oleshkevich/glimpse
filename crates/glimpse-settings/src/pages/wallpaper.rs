use adw::prelude::*;
use gettextrs::gettext;
use gtk4::{gdk, gio, glib};
use relm4::prelude::*;

use super::Output;
use crate::ui::ui;

const WIDTH: usize = 320;
const HEIGHT: usize = 180;
const SAMPLES: [([u8; 3], [u8; 3]); 6] = [
    ([26, 95, 180], [220, 138, 221]),
    ([255, 163, 72], [165, 29, 45]),
    ([143, 240, 164], [28, 113, 216]),
    ([36, 31, 49], [129, 61, 156]),
    ([249, 240, 107], [230, 97, 0]),
    ([153, 193, 241], [38, 162, 105]),
];

ui!(View: adw::ToolbarView = "wallpaper" {
    preview: gtk::Picture,
    display: adw::ComboRow,
    separate: adw::SwitchRow,
    pictures: adw::PreferencesGroup,
    options: adw::PreferencesGroup,
    gallery: gtk::FlowBox,
    add: gtk::Button,
    fit: adw::ComboRow,
    color: gtk::ColorDialogButton,
    slideshow: adw::SwitchRow,
    backdrop_picture: adw::ComboRow,
    interval: adw::ComboRow,
    order: adw::ComboRow,
    transition: adw::ComboRow,
    duration: adw::SpinRow,
    backdrop: adw::SwitchRow,
    backdrop_options: adw::PreferencesGroup,
});

pub struct Wallpaper {
    view: View,
    textures: Vec<gdk::Texture>,
    shared: usize,
    own: [Option<usize>; 2],
    display: usize,
    slideshow: bool,
}

#[derive(Debug)]
pub enum Input {
    Display(u32),
    Override(bool),
    Pick(usize),
    Fit(u32),
    Slideshow(bool),
    AddDialog,
    Add(gio::File),
    Backdrop(bool),
}

pub fn sample(at: usize) -> gdk::Texture {
    let (from, to) = SAMPLES[at % SAMPLES.len()];
    let mut pixels = Vec::with_capacity(WIDTH * HEIGHT * 3);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let along = (x + y) as f32 / (WIDTH + HEIGHT) as f32;
            for channel in 0..3 {
                let (a, b) = (f32::from(from[channel]), f32::from(to[channel]));
                pixels.push((a + (b - a) * along) as u8);
            }
        }
    }
    gdk::MemoryTexture::new(
        WIDTH as i32,
        HEIGHT as i32,
        gdk::MemoryFormat::R8g8b8,
        &glib::Bytes::from_owned(pixels),
        WIDTH * 3,
    )
    .upcast()
}

#[relm4::component(pub)]
impl SimpleComponent for Wallpaper {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            preview {
                #[watch]
                set_paintable: Some(&model.textures[model.shown()]),
            },
            #[template_child]
            display {
                connect_selected_notify[sender] => move |row| {
                    sender.input(Input::Display(row.selected()));
                },
            },
            #[template_child]
            pictures {
                #[watch]
                set_sensitive: model.editable(),
            },
            #[template_child]
            options {
                #[watch]
                set_sensitive: model.editable(),
            },
            #[template_child]
            gallery {
                connect_child_activated[sender] => move |_, child| {
                    sender.input(Input::Pick(child.index() as usize));
                },
            },
            #[template_child]
            add {
                connect_clicked => Input::AddDialog,
            },
            #[template_child]
            fit {
                connect_selected_notify[sender] => move |row| {
                    sender.input(Input::Fit(row.selected()));
                },
            },
            #[template_child]
            slideshow {
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::Slideshow(row.is_active()));
                },
            },
            #[template_child]
            interval {
                #[watch]
                set_visible: model.slideshow,
            },
            #[template_child]
            order {
                #[watch]
                set_visible: model.slideshow,
            },
            #[template_child]
            backdrop {
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::Backdrop(row.is_active()));
                },
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let model = Wallpaper {
            view: root.clone(),
            textures: (0..SAMPLES.len()).map(sample).collect(),
            shared: 0,
            own: [None, None],
            display: 0,
            slideshow: false,
        };
        let widgets = view_output!();
        super::choose_file(&root.backdrop_picture, 1, gettext("Choose a Picture"));
        for texture in &model.textures {
            root.gallery.append(&thumbnail(texture));
        }
        let input = sender.input_sender().clone();
        root.separate.connect_active_notify(move |row| {
            let _ = input.send(Input::Override(row.is_active()));
        });
        super::reveal(&root.transition, &root.duration, |at| at == 1);
        root.color.set_rgba(&gdk::RGBA::BLACK);
        model.fill();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Display(at) => self.display = (at as usize).min(self.own.len()),
            Input::Override(on) => {
                if let Some(own) = self.own_mut()
                    && own.is_some() != on
                {
                    *own = None;
                    if on {
                        let shared = self.shared;
                        if let Some(own) = self.own_mut() {
                            *own = Some(shared);
                        }
                    }
                }
            }
            Input::Pick(at) => match self.own_mut() {
                Some(own) => *own = Some(at),
                None => self.shared = at,
            },
            Input::Fit(fit) => self.view.preview.set_content_fit(match fit {
                0 => gtk::ContentFit::Cover,
                1 => gtk::ContentFit::Contain,
                2 => gtk::ContentFit::Fill,
                _ => gtk::ContentFit::ScaleDown,
            }),
            Input::Slideshow(on) => self.slideshow = on,
            Input::AddDialog => {
                let window = self.view.root().and_downcast::<gtk::Window>();
                let images = gtk::FileFilter::new();
                images.add_mime_type("image/*");
                images.set_name(Some(&gettext("Pictures")));
                gtk::FileDialog::builder()
                    .title(gettext("Add Picture"))
                    .default_filter(&images)
                    .build()
                    .open(window.as_ref(), gio::Cancellable::NONE, move |file| {
                        if let Ok(file) = file {
                            sender.input(Input::Add(file));
                        }
                    });
                return;
            }
            Input::Add(file) => match gdk::Texture::from_file(&file) {
                Ok(texture) => {
                    self.view.gallery.append(&thumbnail(&texture));
                    self.textures.push(texture);
                    sender.input(Input::Pick(self.textures.len() - 1));
                }
                Err(_) => {
                    let title = gettext("This picture can’t be opened");
                    let _ = sender.output(Output::Toast(title));
                }
            },
            Input::Backdrop(on) => self.view.backdrop_options.set_sensitive(on),
        }
        self.fill();
    }
}

fn thumbnail(texture: &gdk::Texture) -> gtk::Picture {
    let picture = gtk::Picture::for_paintable(texture);
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_size_request(120, 72);
    picture.set_overflow(gtk::Overflow::Hidden);
    picture.add_css_class("gallery-picture");
    picture.set_alternative_text(Some(&gettext("Picture")));
    picture
}

impl Wallpaper {
    fn own_mut(&mut self) -> Option<&mut Option<usize>> {
        let at = self.display.checked_sub(1)?;
        self.own.get_mut(at)
    }

    fn own(&self) -> Option<usize> {
        self.display
            .checked_sub(1)
            .and_then(|at| self.own.get(at).copied().flatten())
    }

    fn shown(&self) -> usize {
        self.own().unwrap_or(self.shared)
    }

    fn editable(&self) -> bool {
        self.display == 0 || self.own().is_some()
    }

    fn fill(&self) {
        let ui = &self.view;
        ui.separate.set_visible(self.display > 0);
        ui.separate.set_active(self.own().is_some());
        if let Some(child) = ui.gallery.child_at_index(self.shown() as i32) {
            ui.gallery.select_child(&child);
        }
    }
}
