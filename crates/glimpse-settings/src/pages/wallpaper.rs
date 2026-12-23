use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_config::{Config, ConfigError, Fit, WallpaperOutput, set_item};
use gtk4::gdk_pixbuf::Pixbuf;
use gtk4::{gdk, glib};
use relm4::prelude::*;
use toml_edit::{DocumentMut, Item, TableLike, value};

use super::{Output, pick_picture};
use crate::bind::{Bindings, file_name, name, path};
use crate::store::{Access, Key, Store};
use crate::ui::ui;

const WIDTH: i32 = 320;
const HEIGHT: i32 = 180;
const SAMPLES: [([u8; 3], [u8; 3]); 6] = [
    ([26, 95, 180], [220, 138, 221]),
    ([255, 163, 72], [165, 29, 45]),
    ([143, 240, 164], [28, 113, 216]),
    ([36, 31, 49], [129, 61, 156]),
    ([249, 240, 107], [230, 97, 0]),
    ([153, 193, 241], [38, 162, 105]),
];
const IMAGE: Key = &["wallpaper", "image"];
const IMAGE_DARK: Key = &["wallpaper", "image-dark"];
const OUTPUTS: Key = &["wallpaper", "outputs"];

ui!(View: adw::ToolbarView = "wallpaper" {
    preview: gtk::Picture,
    display: adw::ComboRow,
    separate: adw::SwitchRow,
    pictures: adw::PreferencesGroup,
    dark_options: adw::PreferencesGroup,
    dark_picture: adw::ActionRow,
    dark_picture_clear: gtk::Button,
    options: adw::PreferencesGroup,
    gallery: gtk::FlowBox,
    add: gtk::Button,
    fit: adw::ComboRow,
    color: gtk::ColorDialogButton,
    transition: adw::ComboRow,
    duration: adw::SpinRow,
    backdrop_value: gtk::Label,
    backdrop: adw::SwitchRow,
    backdrop_options: adw::PreferencesGroup,
    backdrop_blur: gtk::Scale,
    backdrop_picture: adw::ActionRow,
    backdrop_picture_clear: gtk::Button,
});

pub struct Wallpaper {
    view: View,
    store: Rc<Store>,
    outputs: Vec<String>,
    display: Option<usize>,
    pictures: Vec<PathBuf>,
    preview: Preview,
}

#[derive(Debug)]
pub enum Input {
    Show,
    Display(u32),
    Separate(bool),
    Pick(usize),
    AddDialog,
    Add(PathBuf),
    DarkDialog,
    Dark(Option<PathBuf>),
}

pub struct Preview {
    picture: gtk::Picture,
    live: bool,
    shown: Rc<RefCell<Option<Option<PathBuf>>>>,
}

impl Preview {
    pub fn new(picture: &gtk::Picture, live: bool) -> Self {
        Self {
            picture: picture.clone(),
            live,
            shown: Rc::default(),
        }
    }

    pub fn show(&self, wanted: Option<PathBuf>) {
        if self.shown.borrow().as_ref() == Some(&wanted) {
            return;
        }
        self.shown.replace(Some(wanted.clone()));
        let (picture, live, shown) = (self.picture.clone(), self.live, Rc::clone(&self.shown));
        relm4::spawn_local(async move {
            let texture = match &wanted {
                Some(path) => texture(path.clone(), live).await,
                None => None,
            };
            if shown.borrow().as_ref() == Some(&wanted) {
                picture.set_paintable(texture.as_ref());
            }
        });
    }
}

fn sample(at: usize) -> gdk::Texture {
    let (from, to) = SAMPLES[at % SAMPLES.len()];
    let mut pixels = Vec::new();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let along = (x + y) as f32 / (WIDTH + HEIGHT) as f32;
            for channel in 0..3 {
                let (a, b) = (f32::from(from[channel]), f32::from(to[channel]));
                pixels.push((a + (b - a) * along) as u8);
            }
        }
    }
    let bytes = glib::Bytes::from_owned(pixels);
    let row = WIDTH as usize * 3;
    gdk::MemoryTexture::new(WIDTH, HEIGHT, gdk::MemoryFormat::R8g8b8, &bytes, row).upcast()
}

fn sample_path(at: usize) -> PathBuf {
    PathBuf::from(format!("{}.jpg", at + 1))
}

fn decode(path: &Path) -> Option<gdk::Texture> {
    let path = glimpse_config::resolve_image(path)?;
    let pixels = Pixbuf::from_file_at_scale(path, WIDTH * 2, HEIGHT * 2, true).ok()?;
    let pixels = pixels.apply_embedded_orientation().unwrap_or(pixels);
    let format = match pixels.has_alpha() {
        true => gdk::MemoryFormat::R8g8b8a8,
        false => gdk::MemoryFormat::R8g8b8,
    };
    let texture = gdk::MemoryTexture::new(
        pixels.width(),
        pixels.height(),
        format,
        &pixels.read_pixel_bytes(),
        pixels.rowstride() as usize,
    );
    Some(texture.upcast())
}

async fn texture(path: PathBuf, live: bool) -> Option<gdk::Texture> {
    if !live {
        return Some(sample(
            (0..6).find(|at| sample_path(*at) == path).unwrap_or(0),
        ));
    }
    relm4::spawn_blocking(move || decode(&path)).await.ok()?
}

fn output<'a>(
    document: &'a mut DocumentMut,
    merged: &[WallpaperOutput],
    monitor: &str,
) -> Result<Option<&'a mut dyn TableLike>, ConfigError> {
    let absent = |document: &DocumentMut| {
        let table = document.get("wallpaper");
        table.and_then(|table| table.get("outputs")).is_none()
    };
    if absent(document) {
        let mut list = toml::Table::new();
        let outputs = toml::Value::try_from(merged).map_err(|error| ConfigError::Schema {
            message: error.to_string(),
        })?;
        list.insert("outputs".into(), outputs);
        let mut seed: DocumentMut =
            list.to_string()
                .parse()
                .map_err(|error: toml_edit::TomlError| ConfigError::Schema {
                    message: error.to_string(),
                })?;
        let mut list = seed.remove("outputs");
        if merged.is_empty() {
            list = Some(Item::ArrayOfTables(toml_edit::ArrayOfTables::new()));
        }
        set_item(document, OUTPUTS, list)?;
    }
    let list = &mut document["wallpaper"]["outputs"];
    let named =
        |table: &dyn TableLike| table.get("monitor").and_then(Item::as_str) == Some(monitor);
    if let Item::ArrayOfTables(tables) = list {
        let held = tables.iter().position(|table| named(table));
        let at = match held {
            Some(at) => at,
            None => {
                let mut table = toml_edit::Table::new();
                table.insert("monitor", value(monitor));
                tables.push(table);
                tables.len() - 1
            }
        };
        return Ok(tables.get_mut(at).map(|table| table as &mut dyn TableLike));
    }
    let Some(entries) = list.as_array_mut() else {
        return Ok(None);
    };
    let held = entries
        .iter()
        .position(|entry| entry.as_inline_table().is_some_and(|table| named(table)));
    let at = held.unwrap_or_else(|| {
        let mut table = toml_edit::InlineTable::new();
        table.insert("monitor", monitor.into());
        entries.push(table);
        entries.len() - 1
    });
    Ok(entries
        .get_mut(at)
        .and_then(toml_edit::Value::as_inline_table_mut)
        .map(|table| table as &mut dyn TableLike))
}

fn drop_bare(document: &mut DocumentMut) {
    let list = &mut document["wallpaper"]["outputs"];
    if let Item::ArrayOfTables(tables) = list {
        tables.retain(|table| table.len() > 1);
    } else if let Some(entries) = list.as_array_mut() {
        entries.retain(|entry| entry.as_inline_table().is_none_or(|table| table.len() > 1));
    }
}

#[relm4::component(pub)]
impl SimpleComponent for Wallpaper {
    type Init = Rc<Bindings>;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            display {
                connect_selected_notify[sender] => move |row| {
                    sender.input(Input::Display(row.selected()));
                },
            },
            #[template_child]
            dark_picture {
                set_use_markup: false,
                connect_activated => Input::DarkDialog,
            },
            #[template_child]
            dark_picture_clear {
                connect_clicked => Input::Dark(None),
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
        }
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let store = Rc::clone(bindings.store());
        let live = bindings.live();
        let displays = match live {
            true => super::displays(&*root),
            false => vec![
                ("DP-1".into(), gettext("Desk Display")),
                ("eDP-1".into(), gettext("Built-in Display")),
            ],
        };
        let mut labels = vec![gettext("All Displays")];
        labels.extend(displays.iter().map(|(_, label)| label.clone()));
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        root.display.set_model(Some(&super::choices(&labels)));
        root.display.set_visible(displays.len() > 1);

        let model = Wallpaper {
            view: root.clone(),
            store: Rc::clone(&store),
            outputs: displays
                .into_iter()
                .map(|(connector, _)| connector)
                .collect(),
            display: None,
            pictures: match live {
                true => Vec::new(),
                false => (0..SAMPLES.len()).map(sample_path).collect(),
            },
            preview: Preview::new(&root.preview, live),
        };
        let widgets = view_output!();
        bindings.track(&root.gallery, &gettext("Picture"), &[IMAGE]);
        bindings.track(
            &root.dark_picture,
            &root.dark_picture.title(),
            &[IMAGE_DARK],
        );
        bindings.track(
            &root.display,
            &gettext("Wallpapers per Display"),
            &[OUTPUTS],
        );
        options(&bindings, &root);
        backdrop(&bindings, &root);

        let (input, held) = (sender.input_sender().clone(), Rc::clone(&store));
        root.separate.connect_active_notify(move |row| {
            if !held.showing() {
                let _ = input.send(Input::Separate(row.is_active()));
            }
        });
        let input = sender.input_sender().clone();
        store.connect_changed(move |_| {
            let _ = input.send(Input::Show);
        });
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Show => {}
            Input::Display(at) => self.display = (at as usize).checked_sub(1),
            Input::Separate(on) => {
                if on != self.own().is_some() {
                    match on {
                        true => self.assign(&[("image", self.image())]),
                        false => self.assign(&[("image", None), ("image-dark", None)]),
                    }
                }
            }
            Input::Pick(at) => {
                if let Some(picture) = self.pictures.get(at) {
                    self.assign(&[("image", Some(picture.clone()))]);
                }
            }
            Input::AddDialog => {
                let input = sender.input_sender().clone();
                pick_picture(&self.view.add, &gettext("Add Picture"), move |file| {
                    if let Some(file) = file {
                        let _ = input.send(Input::Add(file));
                    }
                });
            }
            Input::Add(file) => match Pixbuf::file_info(&file) {
                Some(_) => self.assign(&[("image", Some(file))]),
                None => {
                    let title = gettext("This picture can’t be opened");
                    let _ = sender.output(Output::Toast(title));
                }
            },
            Input::Dark(picture) => self.assign(&[("image-dark", picture)]),
            Input::DarkDialog => {
                let input = sender.input_sender().clone();
                let title = gettext("Choose a Picture");
                pick_picture(&self.view.dark_picture, &title, move |file| {
                    if file.is_some() {
                        let _ = input.send(Input::Dark(file));
                    }
                });
            }
        }
        self.fill();
    }
}

fn options(bindings: &Bindings, ui: &View) {
    bindings.choice(
        &ui.fit,
        &["wallpaper", "fit"],
        &["cover", "contain", "fill", "center"],
        |config| name(&config.wallpaper.fit),
    );
    let (shown, read) = (ui.color.clone(), ui.color.clone());
    let changed = bindings.bind(
        &ui.color,
        &gettext("Background Color"),
        &["wallpaper", "color"],
        move |config| {
            if let Ok(color) = config.wallpaper.color.parse::<gdk::RGBA>() {
                shown.set_rgba(&color);
            }
        },
        move || {
            let color = read.rgba();
            let byte = |channel: f32| (channel * 255.0).round() as u8;
            Some(value(format!(
                "#{:02x}{:02x}{:02x}",
                byte(color.red()),
                byte(color.green()),
                byte(color.blue())
            )))
        },
    );
    ui.color.connect_rgba_notify(move |_| {
        changed();
    });
    bindings.choice(
        &ui.transition,
        &["wallpaper", "transition"],
        &["none", "fade"],
        |config| name(&config.wallpaper.transition),
    );
    super::reveal(&ui.transition, &ui.duration, |at| at == 1);
    bindings.whole(&ui.duration, &["wallpaper", "transition-ms"], |config| {
        config.wallpaper.transition_ms.into()
    });
}

fn backdrop(bindings: &Bindings, ui: &View) {
    bindings.switch(
        &ui.backdrop,
        &["wallpaper", "backdrop", "enabled"],
        |config| config.wallpaper.backdrop.enabled,
    );
    bindings.number(
        &ui.backdrop_blur,
        &ui.backdrop_blur.adjustment(),
        &gettext("Overview Blur"),
        &["wallpaper", "backdrop", "blur-radius"],
        |config| config.wallpaper.backdrop.blur_radius.into(),
        |blur| value(blur.round() as i64),
    );
    bindings.picture(
        (&ui.backdrop_picture, &ui.backdrop_picture_clear),
        [
            &["wallpaper", "backdrop", "image"],
            &["wallpaper", "backdrop", "image-dark"],
        ],
        gettext("Same as Wallpaper"),
        |config| {
            let backdrop = &config.wallpaper.backdrop;
            [backdrop.image.clone(), backdrop.image_dark.clone()]
        },
    );
    let (label, group) = (ui.backdrop_value.clone(), ui.backdrop_options.clone());
    bindings.store().connect_changed(move |store| {
        let on = store.config().wallpaper.backdrop.enabled;
        label.set_label(&if on { gettext("On") } else { gettext("Off") });
        group.set_sensitive(on && store.access() == Access::Ready);
    });
}

impl Wallpaper {
    fn monitor(&self) -> Option<&String> {
        self.outputs.get(self.display?)
    }

    fn own(&self) -> Option<WallpaperOutput> {
        let monitor = self.monitor()?;
        let config = self.store.config();
        let held = config.wallpaper.outputs.iter();
        held.filter(|output| output.image.is_some() || output.image_dark.is_some())
            .find(|output| output.monitor == *monitor)
            .cloned()
    }

    fn image(&self) -> Option<PathBuf> {
        let shared = self.store.config().wallpaper.image.clone();
        self.own().and_then(|own| own.image).or(shared)
    }

    fn own_dark(&self) -> Option<PathBuf> {
        match self.display {
            Some(_) => self.own()?.image_dark,
            None => self.store.config().wallpaper.image_dark.clone(),
        }
    }

    fn image_dark(&self) -> Option<PathBuf> {
        let shared = self.store.config().wallpaper.image_dark.clone();
        self.own_dark().or(shared)
    }

    fn assign(&self, changes: &[(&'static str, Option<PathBuf>)]) {
        let items: Vec<(&'static str, Option<Item>)> = changes
            .iter()
            .map(|(key, picture)| (*key, picture.clone().map(path)))
            .collect();
        let saved = match self.monitor().cloned() {
            None => self.store.set(
                items
                    .into_iter()
                    .map(|(key, item)| (if key == "image" { IMAGE } else { IMAGE_DARK }, item))
                    .collect(),
            ),
            Some(monitor) => {
                let merged = self.store.config().wallpaper.outputs.clone();
                self.store.edit(move |document| {
                    if let Some(table) = output(document, &merged, &monitor)? {
                        for (key, item) in &items {
                            match item {
                                Some(item) => table.insert(key, item.clone()),
                                None => table.remove(key),
                            };
                        }
                    }
                    drop_bare(document);
                    Ok(())
                })
            }
        };
        match saved {
            Ok(()) => self.store.write(),
            Err(error) => tracing::warn!(%error, "the wallpaper was refused"),
        }
    }

    fn listed(&self, config: &Config) -> Vec<PathBuf> {
        let wallpaper = &config.wallpaper;
        let default = self.store.file().and(Config::default().wallpaper.image);
        let mut listed = self.pictures.clone();
        let own = wallpaper
            .outputs
            .iter()
            .flat_map(|output| [&output.image, &output.image_dark]);
        let shared = [&wallpaper.image, &wallpaper.image_dark, &default];
        for picture in shared.into_iter().chain(own).flatten() {
            if !listed.contains(picture) && (self.store.file().is_some() || picture.is_relative()) {
                listed.push(picture.clone());
            }
        }
        listed
    }

    fn fill(&mut self) {
        let ui = &self.view;
        let config = self.store.config();
        let listed = self.listed(&config);
        if listed != self.pictures || ui.gallery.first_child().is_none() {
            ui.gallery.remove_all();
            for picture in &listed {
                ui.gallery
                    .append(&thumbnail(picture, self.store.file().is_some()));
            }
            self.pictures = listed;
        }
        let own = self.own().is_some();
        ui.separate.set_visible(self.display.is_some());
        self.store.quietly(|| ui.separate.set_active(own));
        ui.options.set_visible(self.display.is_none());
        let editable = self.store.access() == Access::Ready && (self.display.is_none() || own);
        ui.pictures.set_sensitive(editable);
        ui.dark_options.set_sensitive(editable);
        let (image, dark) = (self.image(), self.image_dark());
        let at = self
            .pictures
            .iter()
            .position(|listed| Some(listed) == image.as_ref());
        match at.and_then(|at| ui.gallery.child_at_index(at as i32)) {
            Some(child) => ui.gallery.select_child(&child),
            None => ui.gallery.unselect_all(),
        }
        let name = dark.as_deref().map(file_name);
        ui.dark_picture
            .set_subtitle(&name.unwrap_or_else(|| gettext("Same Picture")));
        ui.dark_picture_clear.set_visible(self.own_dark().is_some());
        ui.preview.set_content_fit(match config.wallpaper.fit {
            Fit::Cover => gtk::ContentFit::Cover,
            Fit::Contain => gtk::ContentFit::Contain,
            Fit::Fill => gtk::ContentFit::Fill,
            Fit::Center => gtk::ContentFit::ScaleDown,
        });
        let night = super::glimpse_is_dark(&config);
        self.preview.show(dark.filter(|_| night).or(image));
    }
}

fn thumbnail(path: &Path, live: bool) -> gtk::Overlay {
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_alternative_text(Some(&file_name(path)));
    let (held, path) = (picture.downgrade(), path.to_path_buf());
    relm4::spawn_local(async move {
        let texture = texture(path, live).await;
        if let Some(picture) = held.upgrade() {
            picture.set_paintable(texture.as_ref());
        }
    });
    let frame = gtk::Overlay::new();
    frame.set_size_request(160, 100);
    frame.set_overflow(gtk::Overflow::Hidden);
    frame.add_css_class("gallery-picture");
    frame.add_overlay(&picture);
    frame
}

#[cfg(test)]
#[path = "../../tests/unit/wallpaper.rs"]
mod tests;
