use super::*;
use crate::applet::runtime::{AppletStatus, SlotInfo};
use crate::components::panel::Zone;
use futures_util::StreamExt;
use glimpse_dbus::{
    gtk_actions::{GtkActionsProxy, object_path},
    panel::Panel1Proxy,
    panel_bus_name,
    testing::PrivateBus,
};
use std::time::Duration;
use zbus::proxy::CacheProperties;

const APP_ID: &str = "me.test.Custom_panel-1";

#[test]
fn panel_api_is_instance_local() {
    if std::env::var_os("GLIMPSE_CONTROL_TEST").is_none() {
        let bus = PrivateBus::start();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "control::tests::panel_api_is_instance_local",
                "--nocapture",
            ])
            .env("DBUS_SESSION_BUS_ADDRESS", bus.address())
            .env("GLIMPSE_CONTROL_TEST", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let app = gio::Application::new(Some(APP_ID), gio::ApplicationFlags::empty());
    app.register(gio::Cancellable::NONE).unwrap();
    let status =
        glimpse_widgets::actions::ComponentActions::install(&app, "test", Err("rejected".into()));
    let actions = gio::SimpleActionGroup::new();
    let bar = glib::VariantDict::new(None);
    bar.insert("Index", 0u32);
    bar.insert("Connector", "DP-1");
    bar.insert("Edge", "top");
    let other = glib::VariantDict::new(None);
    other.insert("Index", 1u32);
    other.insert("Connector", "DP-2");
    other.insert("Edge", "bottom");
    let visibility = gio::SimpleAction::new_stateful(
        "visibility",
        Some(&<(String, String, String, u32)>::static_variant_type()),
        &Variant::array_from_iter_with_type(glib::VariantTy::VARDICT, [bar.end(), other.end()]),
    );
    let requests = Rc::new(RefCell::new(Vec::new()));
    let received = requests.clone();
    visibility.connect_activate(move |_, args| {
        received.borrow_mut().push(
            args.unwrap()
                .get::<(String, String, String, u32)>()
                .unwrap(),
        );
    });
    actions.add_action(&visibility);
    let dismiss = gio::SimpleAction::new("close-popovers", None);
    dismiss.connect_activate(move |_, _| status.report(Ok(())));
    actions.add_action(&dismiss);
    for (id, own_view) in [("applet.1", false), ("applet.2", true)] {
        let applet = AppletStatus {
            slot: SlotInfo {
                connector: "DP-1".into(),
                position: glimpse_config::Position::Top,
                zone: Zone::End,
                index: u32::from(own_view),
                name: "network".into(),
            },
            kind: Some("network".into()),
            alive: true,
            own_view,
            popover: false,
            indicators: vec![],
        };
        let action = gio::SimpleAction::new_stateful(
            id,
            Some(&<(String, Variant)>::static_variant_type()),
            &applet.to_variant(id),
        );
        let group = actions.downgrade();
        action.connect_activate(move |action, parameter| {
            let (verb, _) = parameter.unwrap().get::<(String, Variant)>().unwrap();
            if verb == "click" {
                group.upgrade().unwrap().remove_action(id);
            } else {
                let state = glib::VariantDict::new(action.state().as_ref());
                state.insert("Popover", verb == "open");
                action.set_state(&state.end());
            }
        });
        actions.add_action(&action);
    }
    let control = install(&app, &actions).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    glib::MainContext::default()
        .block_on(runtime.spawn(async {
            tokio::time::timeout(Duration::from_secs(8), exercise())
                .await
                .unwrap();
        }))
        .unwrap();
    assert_eq!(requests.borrow().len(), 6);
    for (request, verb) in requests
        .borrow()
        .iter()
        .zip(["show", "hide", "toggle", "reveal", "conceal"])
    {
        assert_eq!(request, &(verb.into(), "DP-1".into(), "top".into(), 250));
    }
    assert_eq!(
        requests.borrow()[5],
        ("show".into(), "".into(), "".into(), 0)
    );
    drop(control);
    install(&app, &actions).unwrap();
}

fn assert_error(result: zbus::Result<()>, suffix: &str) {
    let zbus::Error::MethodError(name, _, _) = result.unwrap_err() else {
        panic!("expected D-Bus error")
    };
    assert_eq!(
        name.as_str(),
        format!("org.freedesktop.DBus.Error.{suffix}")
    );
}

async fn exercise() {
    let client = zbus::Connection::session().await.unwrap();
    let name = panel_bus_name(APP_ID);
    let dbus = zbus::fdo::DBusProxy::new(&client).await.unwrap();
    let owner = dbus
        .get_name_owner(name.as_str().try_into().unwrap())
        .await
        .unwrap();
    assert_eq!(
        owner,
        dbus.get_name_owner(APP_ID.try_into().unwrap())
            .await
            .unwrap()
    );
    let panel = Panel1Proxy::builder(&client)
        .destination(owner.clone())
        .unwrap()
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .unwrap();
    let metadata = GtkActionsProxy::builder(&client)
        .destination(owner.clone())
        .unwrap()
        .path(object_path(APP_ID))
        .unwrap()
        .build()
        .await
        .unwrap();
    let gtk = metadata.describe_all().await.unwrap();
    assert_eq!(gtk.len(), 2);
    assert_eq!(<&str>::try_from(&gtk["version"].2[0]).unwrap(), "test");
    let verdict = |value: &zbus::zvariant::OwnedValue| {
        let state = zbus::zvariant::Structure::try_from(value.clone()).unwrap();
        <(bool, String)>::try_from(state).unwrap()
    };
    assert_eq!(
        verdict(&gtk["config-status"].2[0]),
        (false, "rejected".into())
    );
    panel.close_popovers().await.unwrap();
    let gtk = metadata.describe_all().await.unwrap();
    assert_eq!(verdict(&gtk["config-status"].2[0]), (true, String::new()));

    let bars = panel.bars().await.unwrap();
    assert_eq!(bars[0].len(), 3);
    assert_eq!(<&str>::try_from(&bars[0]["Connector"]).unwrap(), "DP-1");
    for verb in ["show", "hide", "toggle", "reveal", "conceal"] {
        panel
            .set_visibility(verb, "DP-1", "top", 250)
            .await
            .unwrap();
    }
    panel.set_visibility("show", "", "", 0).await.unwrap();
    for (output, edge) in [("DP-999", ""), ("DP-1", "bottom"), ("", "left")] {
        assert_error(
            panel.set_visibility("hide", output, edge, 0).await,
            "UnknownObject",
        );
    }
    assert_error(panel.set_visibility("bad", "", "", 0).await, "InvalidArgs");
    assert_error(
        panel.set_visibility("show", "", "up", 0).await,
        "InvalidArgs",
    );
    let applets = panel.applets().await.unwrap();
    assert_eq!(applets.len(), 2);
    assert_eq!(applets[0].len(), 11);
    assert_eq!(<&str>::try_from(&applets[0]["Id"]).unwrap(), "applet.1");
    assert_error(panel.click("applet.2", 1).await, "InvalidArgs");
    assert_error(panel.scroll("applet.2", 1., 0.).await, "InvalidArgs");
    assert_error(panel.scroll("applet.1", f64::NAN, 1.).await, "InvalidArgs");
    assert_error(panel.open("visibility").await, "UnknownObject");
    let properties = zbus::fdo::PropertiesProxy::builder(&client)
        .destination(owner)
        .unwrap()
        .path(PATH)
        .unwrap()
        .build()
        .await
        .unwrap();
    let mut changes = properties.receive_properties_changed().await.unwrap();
    panel.open("applet.1").await.unwrap();
    let changed = changes.next().await.unwrap();
    assert_eq!(
        &**changed.args().unwrap().invalidated_properties(),
        &["Applets"]
    );
    assert!(bool::try_from(&panel.applets().await.unwrap()[0]["Popover"]).unwrap());
    panel.close("applet.1").await.unwrap();
    assert!(!bool::try_from(&panel.applets().await.unwrap()[0]["Popover"]).unwrap());
    panel.click("applet.1", 1).await.unwrap();
    assert_eq!(panel.applets().await.unwrap().len(), 1);
    assert_error(panel.open("applet.1").await, "UnknownObject");
}
