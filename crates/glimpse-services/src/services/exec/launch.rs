use super::launcher::{panel_env, set_env};
use futures_util::StreamExt;
use gio::glib;
use glimpse_dbus::systemd1::Systemd1ManagerProxy;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::OnceCell;
use zbus::zvariant::Value;

static MANAGER: OnceCell<Systemd1ManagerProxy<'static>> = OnceCell::const_new();
static SERIAL: AtomicU64 = AtomicU64::new(0);
const JOB_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn launch_command(
    command: &[String],
    cwd: Option<&Path>,
    inherit: bool,
    vars: &BTreeMap<String, String>,
    token: Option<&str>,
) -> Result<(), glib::Error> {
    let Some(program) = command.first() else {
        return Ok(());
    };
    let path = glib::find_program_in_path(program)
        .ok_or_else(|| glib::Error::new(glib::FileError::Noent, "program not found"))?;
    let path = path
        .to_str()
        .ok_or_else(|| glib::Error::new(glib::FileError::Inval, "program path is not UTF-8"))?;
    let environment = environment(panel_env(), inherit, token, vars);
    let clean_env = if inherit {
        None
    } else {
        let env = glib::find_program_in_path("env")
            .and_then(|env| env.into_os_string().into_string().ok())
            .ok_or_else(|| glib::Error::new(glib::FileError::Noent, "program not found"))?;
        Some(env)
    };
    let (unit, properties) = transient_unit(
        command,
        path,
        &suffix(),
        cwd,
        clean_env.as_deref(),
        &environment,
    );
    match start(unit, properties).await {
        Ok(result) => return finished(result.as_deref()),
        Err(error) => {
            tracing::debug!(program, %error, "cannot start transient service, spawning directly")
        }
    }
    let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::NONE);
    let variables: Vec<std::ffi::OsString> = environment
        .iter()
        .map(|(name, value)| format!("{name}={value}").into())
        .collect();
    launcher.set_environ(&variables);
    if let Some(cwd) = cwd {
        launcher.set_cwd(cwd);
    }
    let argv: Vec<&std::ffi::OsStr> = command.iter().map(|argument| argument.as_ref()).collect();
    launcher.spawn(&argv).map(drop)
}

pub async fn adopt_processes(program: &str, pids: &[u32]) -> Result<(), glib::Error> {
    let (unit, properties) = scope_unit(program, &suffix(), pids);
    let result = start(unit, properties)
        .await
        .map_err(|error| glib::Error::new(glib::FileError::Failed, &error.to_string()))?;
    finished(result.as_deref())
}

fn suffix() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    )
}

async fn manager() -> zbus::Result<Systemd1ManagerProxy<'static>> {
    let bus = zbus::Connection::session().await?;
    let manager = Systemd1ManagerProxy::new(&bus).await?;
    manager.subscribe().await?;
    Ok(manager)
}

async fn start(
    unit: String,
    properties: Vec<(&'static str, Value<'static>)>,
) -> zbus::Result<Option<String>> {
    let manager = MANAGER.get_or_try_init(manager).await?;
    let mut removed = manager
        .receive_job_removed()
        .await
        .map(glimpse_dbus::events)?;
    let job = manager
        .start_transient_unit(&unit, "fail", &properties, &[])
        .await?;
    let result = async {
        while let Some(delivery) = removed.next().await {
            let glimpse_dbus::Delivery::Item(signal) = delivery else {
                return None;
            };
            if let Ok(args) = signal.args()
                && args.job == job
            {
                return Some(args.result);
            }
        }
        None
    };
    Ok(tokio::time::timeout(JOB_TIMEOUT, result)
        .await
        .ok()
        .flatten())
}

fn finished(result: Option<&str>) -> Result<(), glib::Error> {
    match result {
        None | Some("done") => Ok(()),
        Some(result) => Err(glib::Error::new(
            glib::FileError::Failed,
            &format!("the service ended with {result}"),
        )),
    }
}

fn environment(
    process: Vec<(String, String)>,
    inherit: bool,
    token: Option<&str>,
    vars: &BTreeMap<String, String>,
) -> Vec<(String, String)> {
    let mut environment = Vec::new();
    for (name, value) in &process {
        let kept = if inherit {
            glimpse_config::exec_env_name_allowed(name)
        } else {
            matches!(
                name.as_str(),
                "XDG_RUNTIME_DIR" | "WAYLAND_DISPLAY" | "DISPLAY"
            )
        };
        if kept {
            set_env(&mut environment, name.clone(), value.clone());
        }
    }
    if let Some(token) = token {
        set_env(
            &mut environment,
            "XDG_ACTIVATION_TOKEN".to_owned(),
            token.to_owned(),
        );
    }
    for (name, value) in vars {
        set_env(&mut environment, name.clone(), value.clone());
    }
    environment
}

fn unit_name(program: &str, suffix: &str, kind: &str) -> String {
    let basename = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("program");
    let mut escaped = String::new();
    for (index, byte) in basename.bytes().enumerate() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b':') || byte == b'.' && index > 0
        {
            escaped.push(char::from(byte));
        } else {
            escaped.push_str(&format!("\\x{byte:02x}"));
        }
    }
    format!("app-glimpse-{escaped}-{suffix}.{kind}")
}

fn transient_unit(
    command: &[String],
    path: &str,
    suffix: &str,
    cwd: Option<&Path>,
    clean_env: Option<&str>,
    environment: &[(String, String)],
) -> (String, Vec<(&'static str, Value<'static>)>) {
    let variables: Vec<String> = environment
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    let (exec, variables) = match clean_env {
        None => ((path.to_owned(), command.to_vec(), false), variables),
        Some(env) => {
            let mut argv = vec!["env".to_owned(), "-i".to_owned()];
            argv.extend(variables);
            argv.push(path.to_owned());
            argv.extend(command[1..].iter().cloned());
            ((env.to_owned(), argv, false), Vec::new())
        }
    };
    let mut properties = vec![
        ("ExecStart", Value::from(vec![exec])),
        ("Type", Value::from("exec")),
        ("ExitType", Value::from("cgroup")),
        ("Slice", Value::from("app.slice")),
        ("CollectMode", Value::from("inactive-or-failed")),
        ("Environment", Value::from(variables)),
    ];
    if let Some(cwd) = cwd.and_then(Path::to_str) {
        properties.push(("WorkingDirectory", Value::from(cwd.to_owned())));
    }
    (unit_name(&command[0], suffix, "service"), properties)
}

fn scope_unit(
    program: &str,
    suffix: &str,
    pids: &[u32],
) -> (String, Vec<(&'static str, Value<'static>)>) {
    (
        unit_name(program, suffix, "scope"),
        vec![
            ("PIDs", Value::from(pids.to_vec())),
            ("Slice", Value::from("app.slice")),
            ("CollectMode", Value::from("inactive-or-failed")),
        ],
    )
}

#[cfg(test)]
#[path = "../../../tests/unit/services/exec/launch.rs"]
pub(crate) mod tests;
