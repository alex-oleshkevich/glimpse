use std::rc::Rc;

use adw::prelude::*;
use anyhow::Context as _;
use gettextrs::gettext;
use glimpse_dbus::login1::{Login1ManagerProxy, Login1SessionProxy, session_path};
use gtk4::glib;
use relm4::prelude::*;
use toml_edit::value;

use super::wallpaper::Preview;
use super::{Output, attempt};
use crate::bind::Bindings;
use crate::live;
use crate::ui::ui;

const DATES: [&str; 3] = ["%A, %-d %B", "%a %-d %b", "%Y-%m-%d"];

ui!(View: adw::ToolbarView = "lock" {
    preview: gtk::Picture,
    dim: gtk::Box,
    clock: gtk::Label,
    date: gtk::Label,
    background: adw::ActionRow,
    background_clear: gtk::Button,
    blur: gtk::Scale,
    dim_light: gtk::Scale,
    dim_dark: gtk::Scale,
    date_format: adw::ComboRow,
    prompt: adw::ComboRow,
    lock_now: adw::ActionRow,
});

pub struct Lock {
    live: bool,
}

#[derive(Debug)]
pub enum Input {
    LockNow,
}

fn now(format: &str) -> String {
    glib::DateTime::now_local()
        .and_then(|now| now.format(format))
        .map(|text| glimpse_utils::clean(&text, 80))
        .unwrap_or_default()
}

async fn lock() -> anyhow::Result<()> {
    let bus = live::system().await?;
    let path = session_path(&bus).await.map_err(anyhow::Error::msg)?;
    let session = Login1SessionProxy::builder(&bus)
        .path(path)?
        .build()
        .await?;
    let manager = Login1ManagerProxy::new(&bus).await?;
    let locked = manager.lock_session(&session.id().await?).await;
    locked.context("lock the session")
}

#[relm4::component(pub)]
impl SimpleComponent for Lock {
    type Init = Rc<Bindings>;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            lock_now {
                connect_activated => Input::LockNow,
            },
        }
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Lock {
            live: bindings.live(),
        };
        let widgets = view_output!();

        bindings.picture(
            (&root.background, &root.background_clear),
            [
                &["lock", "background", "image"],
                &["lock", "background", "image-dark"],
            ],
            gettext("Wallpaper"),
            |config| {
                let background = &config.lock.background;
                [background.image.clone(), background.image_dark.clone()]
            },
        );
        bindings.number(
            &root.blur,
            &root.blur.adjustment(),
            &gettext("Blur"),
            &["lock", "background", "blur-radius"],
            |config| config.lock.background.blur_radius.into(),
            |blur| value(blur.round() as i64),
        );
        let percent = |dim: f64| value(dim.round() / 100.0);
        bindings.number(
            &root.dim_light,
            &root.dim_light.adjustment(),
            &gettext("Dim in Light Style"),
            &["lock", "background", "dim"],
            |config| (config.lock.background.dim * 100.0).round(),
            percent,
        );
        bindings.number(
            &root.dim_dark,
            &root.dim_dark.adjustment(),
            &gettext("Dim in Dark Style"),
            &["lock", "background", "dim-dark"],
            |config| (config.lock.background.dim_dark * 100.0).round(),
            percent,
        );
        let examples = DATES.map(now);
        let examples: Vec<&str> = examples.iter().map(String::as_str).collect();
        root.date_format
            .set_model(Some(&gtk::StringList::new(&examples)));
        bindings.choice(
            &root.date_format,
            &["lock", "clock", "date-format"],
            &DATES,
            |config| config.lock.clock.date_format.clone(),
        );
        let mut outputs = vec!["focused".to_owned()];
        if let Some(names) = root.prompt.model().and_downcast::<gtk::StringList>() {
            for (connector, label) in super::displays(&*root) {
                names.append(&label);
                outputs.push(connector);
            }
        }
        bindings.choice(
            &root.prompt,
            &["lock", "prompt-output"],
            &outputs,
            |config| config.lock.prompt_output.clone(),
        );

        let clock = glimpse_config::clock(glimpse_config::twelve_hour());
        root.clock.set_label(&now(clock));
        let preview = Preview::new(&root.preview, bindings.live());
        let (dim, date) = (root.dim.clone(), root.date.clone());
        bindings.store().connect_changed(move |store| {
            let config = store.config();
            let dark = super::glimpse_is_dark(&config);
            let background = &config.lock.background;
            let own = background.image.is_some() || background.image_dark.is_some();
            let (image, image_dark) = match own {
                true => (&background.image, &background.image_dark),
                false => (&config.wallpaper.image, &config.wallpaper.image_dark),
            };
            let shown = image_dark.as_ref().filter(|_| dark).or(image.as_ref());
            preview.show(shown.cloned());
            dim.set_opacity(match dark {
                true => background.dim_dark,
                false => background.dim,
            });
            let text = now(&config.lock.clock.date_format);
            date.set_visible(!text.is_empty());
            date.set_label(&text);
        });
        ComponentParts { model, widgets }
    }

    fn update(&mut self, Input::LockNow: Input, sender: ComponentSender<Self>) {
        let failed = gettext("The screen could not be locked");
        if self.live {
            attempt(sender.output_sender(), None, failed, lock());
        }
    }
}
