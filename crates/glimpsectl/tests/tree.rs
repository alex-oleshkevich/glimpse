use glimpse_dbus::testing::PrivateBus;
use glimpse_dbus::{applet_host_name, own_name, panel_bus_name};
use glimpsectl::cli::{Cli, Command};

#[test]
fn tree_accepts_json_before_or_after_the_subcommand() {
    for args in [
        ["glimpsectl", "--json", "tree"],
        ["glimpsectl", "tree", "--json"],
    ] {
        let cli = Cli::try_parse_from(args).expect("tree arguments parse");
        assert!(cli.json);
        assert!(matches!(cli.command, Command::Tree));
        assert!(cli.command.needs_session_bus());
    }
}

#[tokio::test]
async fn json_tree_reports_bus_names_paths_interfaces_and_custom_instances() {
    let bus = PrivateBus::start();
    let server = bus.connection().await;
    let panel = panel_bus_name("dev-panel");
    let host = applet_host_name("dev-panel");
    own_name(&server, &panel).await.expect("custom panel name");
    own_name(&server, &host)
        .await
        .expect("custom applet host name");

    let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_glimpsectl"))
        .args(["--json", "tree"])
        .env("DBUS_SESSION_BUS_ADDRESS", bus.address())
        .output()
        .await
        .expect("run glimpsectl tree");
    assert!(output.status.success(), "{output:?}");
    let endpoints: Vec<serde_json::Value> =
        serde_json::from_slice(&output.stdout).expect("JSON endpoints");
    assert_eq!(endpoints.len(), 15);
    for (interface, bus_name, path) in [
        (
            "me.aresa.Glimpse.Shell.Panel1",
            panel.as_str(),
            "/me/aresa/Glimpse/Shell/Panel",
        ),
        (
            "me.aresa.Glimpse.Shell.AppletHost1",
            host.as_str(),
            "/me/aresa/Glimpse/Shell/AppletHost",
        ),
    ] {
        let endpoint = endpoints
            .iter()
            .find(|endpoint| endpoint["bus_name"] == bus_name)
            .expect("custom endpoint");
        assert_eq!(endpoint["interface"], interface);
        assert_eq!(endpoint["path"], path);
        assert_eq!(endpoint["state"], "running");
    }
    let idle = endpoints
        .iter()
        .find(|endpoint| endpoint["interface"] == "me.aresa.Glimpse.Session.Idle1")
        .expect("idle endpoint");
    assert_eq!(idle["state"], "offline");
}
