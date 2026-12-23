use std::process::ExitCode;

mod code {
    pub const FAILED: u8 = 1;
    pub const ALREADY_RUNNING: u8 = 4;
    pub const NO_LAYER_SHELL: u8 = 5;
}

#[derive(Debug, thiserror::Error)]
#[error("another glimpse-launcher is running")]
pub struct AlreadyRunning;

#[derive(Debug, thiserror::Error)]
#[error("the compositor does not support the layer shell")]
pub struct NoLayerShell;

pub fn exit_code(error: &anyhow::Error) -> ExitCode {
    ExitCode::from(code(error))
}

fn code(error: &anyhow::Error) -> u8 {
    if error.downcast_ref::<AlreadyRunning>().is_some() {
        code::ALREADY_RUNNING
    } else if error.downcast_ref::<NoLayerShell>().is_some() {
        code::NO_LAYER_SHELL
    } else {
        code::FAILED
    }
}

#[cfg(test)]
#[path = "../tests/unit/errors.rs"]
pub(crate) mod tests;
