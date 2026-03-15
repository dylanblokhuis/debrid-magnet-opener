use std::thread;
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use reqwest::blocking::Client;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;

const API_BASE: &str = "https://api.real-debrid.com/rest/1.0";

#[derive(Debug, Error)]
pub enum RealDebridError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("API request failed ({status}): {message}")]
    Api {
        status: StatusCode,
        message: String,
        code: Option<i64>,
    },
    #[error("Timed out waiting for Real-Debrid status update")]
    Timeout,
    #[error("Torrent entered failed state: {status}")]
    TorrentFailed { status: String },
}

#[derive(Debug, Deserialize)]
struct ApiErrorBody {
    error: Option<String>,
    error_code: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct AddMagnetResponse {
    id: String,
}

#[derive(Debug, Deserialize)]
struct UnrestrictResponse {
    download: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct TorrentFile {
    pub id: i64,
    pub path: String,
    pub bytes: u64,
    pub selected: i32,
}

#[derive(Debug, Deserialize, Clone)]
pub struct TorrentInfo {
    pub id: String,
    pub filename: String,
    pub status: String,
    pub files: Vec<TorrentFile>,
    pub links: Vec<String>,
}

pub struct RealDebridClient {
    client: Client,
    token: String,
}

impl RealDebridClient {
    pub fn new(token: String) -> Result<Self, RealDebridError> {
        let client = Client::builder().timeout(Duration::from_secs(30)).build()?;
        Ok(Self { client, token })
    }

    pub fn validate_token(&self) -> Result<(), RealDebridError> {
        let _: serde_json::Value = self.get_json("/user")?;
        Ok(())
    }

    pub fn add_magnet(&self, magnet: &str) -> Result<String, RealDebridError> {
        let response: AddMagnetResponse = self.post_form_json(
            "/torrents/addMagnet",
            &MagnetForm {
                magnet: magnet.to_string(),
            },
        )?;
        Ok(response.id)
    }

    pub fn get_torrent_info(&self, torrent_id: &str) -> Result<TorrentInfo, RealDebridError> {
        self.get_json(&format!("/torrents/info/{torrent_id}"))
    }

    pub fn select_files(
        &self,
        torrent_id: &str,
        selected_file_ids: &[i64],
    ) -> Result<(), RealDebridError> {
        let files = selected_file_ids
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let _: Option<serde_json::Value> = self.post_form_optional_json(
            &format!("/torrents/selectFiles/{torrent_id}"),
            &SelectFilesForm { files },
        )?;
        Ok(())
    }

    pub fn unrestrict_link(&self, link: &str) -> Result<String, RealDebridError> {
        let response: UnrestrictResponse = self.post_form_json(
            "/unrestrict/link",
            &UnrestrictForm {
                link: link.to_string(),
            },
        )?;
        Ok(response.download)
    }

    pub fn wait_for_file_selection(
        &self,
        torrent_id: &str,
        timeout: Duration,
    ) -> Result<TorrentInfo, RealDebridError> {
        let start = Instant::now();
        loop {
            let info = self.get_torrent_info(torrent_id)?;
            if info.status == "waiting_files_selection" {
                return Ok(info);
            }
            if is_failed_status(&info.status) {
                return Err(RealDebridError::TorrentFailed {
                    status: info.status,
                });
            }
            if start.elapsed() > timeout {
                return Err(RealDebridError::Timeout);
            }
            thread::sleep(Duration::from_secs(2));
        }
    }

    pub fn wait_for_links_ready(
        &self,
        torrent_id: &str,
        timeout: Duration,
    ) -> Result<TorrentInfo, RealDebridError> {
        let start = Instant::now();
        loop {
            let info = self.get_torrent_info(torrent_id)?;
            if !info.links.is_empty() {
                return Ok(info);
            }
            if is_failed_status(&info.status) {
                return Err(RealDebridError::TorrentFailed {
                    status: info.status,
                });
            }
            if start.elapsed() > timeout {
                return Err(RealDebridError::Timeout);
            }
            thread::sleep(Duration::from_secs(2));
        }
    }

    fn get_json<T>(&self, endpoint: &str) -> Result<T, RealDebridError>
    where
        T: DeserializeOwned,
    {
        let url = format!("{API_BASE}{endpoint}");
        let response = self
            .client
            .get(url)
            .bearer_auth(&self.token)
            .send()
            .map_err(RealDebridError::Http)?;
        decode_json_response(response)
    }

    fn post_form_json<T, B>(&self, endpoint: &str, body: &B) -> Result<T, RealDebridError>
    where
        T: DeserializeOwned,
        B: Serialize + ?Sized,
    {
        let url = format!("{API_BASE}{endpoint}");
        let response = self
            .client
            .post(url)
            .bearer_auth(&self.token)
            .form(body)
            .send()
            .map_err(RealDebridError::Http)?;
        decode_json_response(response)
    }

    fn post_form_optional_json<T, B>(
        &self,
        endpoint: &str,
        body: &B,
    ) -> Result<Option<T>, RealDebridError>
    where
        T: DeserializeOwned,
        B: Serialize + ?Sized,
    {
        let url = format!("{API_BASE}{endpoint}");
        let response = self
            .client
            .post(url)
            .bearer_auth(&self.token)
            .form(body)
            .send()
            .map_err(RealDebridError::Http)?;

        if response.status().is_success() {
            if response.status() == StatusCode::NO_CONTENT {
                return Ok(None);
            }
            return Ok(Some(response.json()?));
        }
        Err(build_api_error(response))
    }
}

#[derive(Serialize)]
struct MagnetForm {
    magnet: String,
}

#[derive(Serialize)]
struct SelectFilesForm {
    files: String,
}

#[derive(Serialize)]
struct UnrestrictForm {
    link: String,
}

fn decode_json_response<T>(response: reqwest::blocking::Response) -> Result<T, RealDebridError>
where
    T: DeserializeOwned,
{
    if response.status().is_success() {
        return Ok(response.json()?);
    }
    Err(build_api_error(response))
}

fn build_api_error(response: reqwest::blocking::Response) -> RealDebridError {
    let status = response.status();
    let parsed = response.json::<ApiErrorBody>().ok();
    let message = parsed
        .as_ref()
        .and_then(|v| v.error.clone())
        .unwrap_or_else(|| "Unknown API error".to_string());
    let code = parsed.and_then(|v| v.error_code);
    RealDebridError::Api {
        status,
        message,
        code,
    }
}

fn is_failed_status(status: &str) -> bool {
    matches!(status, "magnet_error" | "error" | "virus" | "dead")
}
