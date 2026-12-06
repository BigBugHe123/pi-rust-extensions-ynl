//! Starts an extension's process-only commands from either executable or library mode.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone)]
pub struct ExtensionRunner {
    program: PathBuf,
    prefix: Vec<OsString>,
}

impl ExtensionRunner {
    pub fn executable(program: PathBuf, name: &str) -> Self {
        Self {
            program,
            prefix: vec![name.into()],
        }
    }

    pub fn library(program: PathBuf, library: PathBuf) -> Self {
        Self {
            program,
            prefix: vec!["--extension-runner".into(), library.into_os_string()],
        }
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.prefix);
        command
    }

    pub fn program(&self) -> &Path {
        &self.program
    }
}
