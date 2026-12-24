use std::collections::BTreeMap;
use std::os::fd::BorrowedFd;
use std::path::{Path, PathBuf};

use gio::glib;
use gio_unix::{DesktopAppInfo, prelude::*};
use glimpse_services::{adopt_processes, exec_expand, launch_command};

const GROUP: &str = "Desktop Entry";

enum Start {
    Adopt(Vec<u32>),
    Spawn(Vec<String>, Option<PathBuf>),
}

pub async fn open(id: String, action: Option<String>, token: Option<String>) -> Result<(), String> {
    let program = id.strip_suffix(".desktop").unwrap_or(&id).to_owned();
    let terminal_token = token.clone();
    let start = tokio::task::spawn_blocking(move || {
        let info = DesktopAppInfo::new(&id).ok_or_else(|| "no such desktop entry".to_owned())?;
        if info.boolean("Terminal") {
            return in_terminal(&info, terminal_token.as_deref())
                .map(Start::Adopt)
                .map_err(|error| error.to_string());
        }
        let filename = info.filename().unwrap_or_default();
        let exec = match action {
            None => info.string("Exec"),
            Some(action) => action_exec(&filename, &action),
        }
        .ok_or_else(|| "the entry has no Exec".to_owned())?;
        let icon = info.string("Icon");
        let argv = exec_expand(&exec, &info.name(), icon.as_deref(), &filename)?;
        let cwd = info
            .string("Path")
            .filter(|path| !path.is_empty())
            .map(|path| PathBuf::from(path.as_str()));
        Ok(Start::Spawn(argv, cwd))
    })
    .await
    .map_err(|error| error.to_string())??;
    match start {
        Start::Adopt(pids) => {
            adopt(&program, &pids).await;
            Ok(())
        }
        Start::Spawn(argv, cwd) => launch_command(
            &argv,
            cwd.as_deref(),
            true,
            &BTreeMap::new(),
            token.as_deref(),
        )
        .await
        .map_err(|error| error.to_string()),
    }
}

fn action_exec(path: &Path, action: &str) -> Option<glib::GString> {
    let file = glib::KeyFile::new();
    file.load_from_file(path, glib::KeyFileFlags::NONE).ok()?;
    file.string(&format!("Desktop Action {action}"), "Exec")
        .ok()
}

pub async fn run(line: String, terminal: bool, token: Option<String>) -> Result<(), String> {
    if !terminal {
        let argv = ["sh".to_owned(), "-c".to_owned(), line];
        return launch_command(&argv, None, true, &BTreeMap::new(), token.as_deref())
            .await
            .map_err(|error| error.to_string());
    }
    let pids = tokio::task::spawn_blocking(move || {
        let entry = shell_entry(&line).ok_or_else(|| "cannot build a shell entry".to_owned())?;
        in_terminal(&entry, token.as_deref()).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())??;
    adopt("shell", &pids).await;
    Ok(())
}

async fn adopt(program: &str, pids: &[u32]) {
    if let Err(error) = adopt_processes(program, pids).await {
        tracing::debug!(%error, "cannot move a terminal into a scope");
    }
}

fn exec_line(line: &str) -> String {
    let quoted = glib::shell_quote(format!("{line}\nexec \"${{SHELL:-sh}}\""));
    format!("sh -c {}", quoted.to_string_lossy()).replace('%', "%%")
}

fn shell_entry(line: &str) -> Option<DesktopAppInfo> {
    let file = glib::KeyFile::new();
    file.set_string(GROUP, "Type", "Application");
    file.set_string(GROUP, "Name", "Shell");
    file.set_string(GROUP, "Exec", &exec_line(line));
    file.set_boolean(GROUP, "Terminal", true);
    DesktopAppInfo::from_keyfile(&file)
}

fn launch_context() -> gio::AppLaunchContext {
    let context = gio::AppLaunchContext::new();
    for (name, _) in std::env::vars_os() {
        if !name
            .to_str()
            .is_some_and(glimpse_config::exec_env_name_allowed)
        {
            context.unsetenv(&name);
        }
    }
    context
}

fn in_terminal(info: &DesktopAppInfo, token: Option<&str>) -> Result<Vec<u32>, glib::Error> {
    let context = launch_context();
    if let Some(token) = token {
        context.setenv("XDG_ACTIVATION_TOKEN", token);
        context.setenv("DESKTOP_STARTUP_ID", token);
    }
    let mut pids = Vec::new();
    let mut collect = |_: &DesktopAppInfo, pid: glib::Pid| pids.extend(u32::try_from(pid.0).ok());
    info.launch_uris_as_manager_with_fds(
        &[],
        Some(&context),
        glib::SpawnFlags::SEARCH_PATH,
        None,
        Some(&mut collect),
        None::<BorrowedFd<'_>>,
        None::<BorrowedFd<'_>>,
        None::<BorrowedFd<'_>>,
    )?;
    Ok(pids)
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/launch.rs"]
pub(crate) mod tests;
