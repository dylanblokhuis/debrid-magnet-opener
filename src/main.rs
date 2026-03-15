mod auth;
mod mpv;
mod real_debrid;
mod selection;

use std::ffi::OsStr;
use std::iter::once;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use thiserror::Error;
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::PCWSTR;
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::real_debrid::RealDebridClient;

const APP_NAME: &str = "Debrid Magnet Opener";
const APP_ID: &str = "DebridMagnetOpener";
const PROG_ID: &str = "DebridMagnetOpener.magnet";

#[derive(Debug, Error)]
enum AppError {
    #[error(transparent)]
    Auth(#[from] auth::AuthError),
    #[error(transparent)]
    Debrid(#[from] real_debrid::RealDebridError),
    #[error(transparent)]
    Selection(#[from] selection::SelectionError),
    #[error(transparent)]
    Mpv(#[from] mpv::MpvError),
}

fn to_wide(value: &str) -> Vec<u16> {
    OsStr::new(value).encode_wide().chain(once(0)).collect()
}

fn show_notice(title: &str, body: &str, icon: MESSAGEBOX_STYLE) {
    let title_w = to_wide(title);
    let body_w = to_wide(body);
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(body_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            MB_OK | icon,
        );
    }
}

fn register_magnet_protocol(exe_path: &Path) -> std::io::Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let command = format!("\"{}\" \"%1\"", exe_path.display());
    let default_icon = format!("\"{}\",0", exe_path.display());

    let (progid_key, _) = hkcu.create_subkey(format!("Software\\Classes\\{PROG_ID}"))?;
    progid_key.set_value("", &APP_NAME)?;
    progid_key.set_value("URL Protocol", &"")?;

    let (icon_key, _) = progid_key.create_subkey("DefaultIcon")?;
    icon_key.set_value("", &default_icon)?;
    let (progid_shell, _) = progid_key.create_subkey("shell\\open\\command")?;
    progid_shell.set_value("", &command)?;

    let (magnet_key, _) = hkcu.create_subkey("Software\\Classes\\magnet")?;
    magnet_key.set_value("", &"URL:Magnet Protocol")?;
    magnet_key.set_value("URL Protocol", &"")?;
    let (open_with, _) = magnet_key.create_subkey("OpenWithProgids")?;
    open_with.set_value(PROG_ID, &"")?;
    let (shell_key, _) = magnet_key.create_subkey("shell\\open\\command")?;
    shell_key.set_value("", &command)?;

    let capabilities_path = format!("Software\\{APP_ID}\\Capabilities");
    let (capabilities_key, _) = hkcu.create_subkey(&capabilities_path)?;
    capabilities_key.set_value("ApplicationName", &APP_NAME)?;
    capabilities_key.set_value(
        "ApplicationDescription",
        &"Handles magnet links with Real-Debrid and queues selected files in mpv.",
    )?;
    let (url_assoc, _) = capabilities_key.create_subkey("URLAssociations")?;
    url_assoc.set_value("magnet", &PROG_ID)?;

    let (registered_apps, _) = hkcu.create_subkey("Software\\RegisteredApplications")?;
    registered_apps.set_value(APP_NAME, &capabilities_path)?;

    if let Some(exe_name) = exe_path.file_name().and_then(|s| s.to_str()) {
        let (apps_key, _) =
            hkcu.create_subkey(format!("Software\\Classes\\Applications\\{exe_name}"))?;
        let (apps_shell, _) = apps_key.create_subkey("shell\\open\\command")?;
        apps_shell.set_value("", &command)?;
    }

    Ok(())
}

fn open_default_apps_settings() {
    let _ = Command::new("cmd")
        .args(["/C", "start", "ms-settings:defaultapps"])
        .spawn();
}

fn handle_magnet_url(magnet_url: &str) -> Result<(), AppError> {
    println!("Handling magnet link...");
    let token = auth::get_or_prompt_token(|candidate| {
        let client = RealDebridClient::new(candidate.to_string()).map_err(|e| e.to_string())?;
        client
            .validate_token()
            .map_err(|error| debrid_error_to_user_string(&error))
    })?;
    let client = RealDebridClient::new(token)?;

    println!("Adding magnet to Real-Debrid...");
    let torrent_id = client.add_magnet(magnet_url)?;

    println!("Waiting for file list...");
    let pending = client.wait_for_file_selection(&torrent_id, Duration::from_secs(180))?;

    let selected_file_ids = selection::select_file_ids(&pending.files)?;
    println!("Starting selected files...");
    client.select_files(&torrent_id, &selected_file_ids)?;

    println!("Waiting for stream links...");
    let ready = client.wait_for_links_ready(&torrent_id, Duration::from_secs(600))?;
    let mut stream_urls = Vec::with_capacity(ready.links.len());
    for link in &ready.links {
        let unrestricted = client.unrestrict_link(link)?;
        stream_urls.push(unrestricted);
    }

    println!("Launching mpv with {} queued item(s)...", stream_urls.len());
    mpv::launch_queue(&stream_urls)?;

    println!(
        "Queued {} file(s) from torrent \"{}\" (ID: {}) in mpv.",
        stream_urls.len(),
        ready.filename,
        ready.id
    );
    Ok(())
}

fn debrid_error_to_user_string(error: &real_debrid::RealDebridError) -> String {
    use real_debrid::RealDebridError;
    match error {
        RealDebridError::Api {
            status,
            message,
            code,
        } => {
            if let Some(code) = code {
                format!("Real-Debrid API error ({status}, code {code}): {message}")
            } else {
                format!("Real-Debrid API error ({status}): {message}")
            }
        }
        _ => error.to_string(),
    }
}

fn app_error_to_user_string(error: &AppError) -> String {
    match error {
        AppError::Debrid(inner) => debrid_error_to_user_string(inner),
        _ => error.to_string(),
    }
}

fn main() {
    let exe_path = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            let message = format!("Could not resolve executable path:\n{error}");
            show_notice("Magnet Handler Error", &message, MB_ICONERROR);
            return;
        }
    };

    if let Err(error) = register_magnet_protocol(&exe_path) {
        let message = format!("Failed to register magnet protocol in HKCU:\n{error}");
        show_notice("Magnet Handler Error", &message, MB_ICONERROR);
        return;
    }

    let mut args = std::env::args();
    let _exe = args.next();
    if let Some(magnet_url) = args.next() {
        if let Err(error) = handle_magnet_url(&magnet_url) {
            let message = app_error_to_user_string(&error);
            show_notice("Magnet Playback Error", &message, MB_ICONERROR);
        }
    } else {
        let message = format!(
            "Registered as a Default Apps candidate.\n\
If another app is still default, open Settings > Apps > Default apps,\n\
search for \"{}\", then set the MAGNET protocol to this app.\n\n\
Default Apps settings will open now.\nExecutable:\n{}",
            APP_NAME,
            exe_path.display()
        );
        show_notice("Magnet Handler Ready", &message, MB_ICONINFORMATION);
        open_default_apps_settings();
    }
}
