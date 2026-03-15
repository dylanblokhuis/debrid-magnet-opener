use std::io;
use std::process::Command;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum MpvError {
    #[error("No stream URLs available to send to mpv.")]
    EmptyQueue,
    #[error("mpv executable not found in PATH.")]
    NotFound,
    #[error("Failed to launch mpv: {0}")]
    Launch(io::Error),
}

pub fn launch_queue(stream_urls: &[String]) -> Result<(), MpvError> {
    if stream_urls.is_empty() {
        return Err(MpvError::EmptyQueue);
    }

    let mut command = Command::new("mpv");
    command.args(stream_urls);
    match command.spawn() {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(MpvError::NotFound),
        Err(error) => Err(MpvError::Launch(error)),
    }
}
