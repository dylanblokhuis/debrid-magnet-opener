use keyring::Entry;
use keyring::Error as KeyringError;
use std::io::{self, Write};
use thiserror::Error;

const SERVICE_NAME: &str = "DebridMagnetOpener";
const ACCOUNT_NAME: &str = "real-debrid-token";

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("Could not access secure credential storage: {0}")]
    Keyring(#[from] KeyringError),
    #[error("Token input failed: {0}")]
    Input(#[from] std::io::Error),
}

pub fn get_or_prompt_token<F>(validate: F) -> Result<String, AuthError>
where
    F: Fn(&str) -> Result<(), String>,
{
    let entry = Entry::new(SERVICE_NAME, ACCOUNT_NAME)?;

    if let Some(stored) = read_stored_token(&entry)? {
        if validate(&stored).is_ok() {
            return Ok(stored);
        }
        eprintln!("Stored Real-Debrid token is invalid or expired. Please enter a new one.");
    }

    loop {
        let token = prompt_password_masked("Enter Real-Debrid API token: ")?;
        if token.trim().is_empty() {
            eprintln!("Token cannot be empty.");
            continue;
        }

        match validate(&token) {
            Ok(()) => {
                entry.set_password(&token)?;
                return Ok(token);
            }
            Err(message) => {
                eprintln!("Token validation failed: {message}");
            }
        }
    }
}

struct RawModeGuard;

impl RawModeGuard {
    fn new() -> io::Result<Self> {
        crossterm::terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

fn prompt_password_masked(prompt: &str) -> Result<String, AuthError> {
    use crossterm::event::{Event, KeyCode, KeyEventKind, read};

    print!("{prompt}");
    io::stdout().flush()?;

    let _raw_mode = RawModeGuard::new()?;
    let mut value = String::new();

    loop {
        match read()? {
            Event::Key(event) if event.kind == KeyEventKind::Press => match event.code {
                KeyCode::Enter => {
                    println!();
                    return Ok(value);
                }
                KeyCode::Backspace => {
                    if value.pop().is_some() {
                        print!("\u{8} \u{8}");
                        io::stdout().flush()?;
                    }
                }
                KeyCode::Char(ch) => {
                    value.push(ch);
                    print!("*");
                    io::stdout().flush()?;
                }
                _ => {}
            },
            _ => {}
        }
    }
}

fn read_stored_token(entry: &Entry) -> Result<Option<String>, AuthError> {
    match entry.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(KeyringError::NoEntry) => Ok(None),
        Err(error) => Err(AuthError::Keyring(error)),
    }
}
