use std::collections::HashSet;
use std::io;
use std::io::Write;

use thiserror::Error;

use crate::real_debrid::TorrentFile;

#[derive(Debug, Error)]
pub enum SelectionError {
    #[error("No files are available to select.")]
    NoFiles,
    #[error("Selection input failed: {0}")]
    Io(#[from] io::Error),
    #[error("Invalid selection: {0}")]
    InvalidInput(String),
}

pub fn select_file_ids(files: &[TorrentFile]) -> Result<Vec<i64>, SelectionError> {
    if files.is_empty() {
        return Err(SelectionError::NoFiles);
    }

    let mut sorted = files.to_vec();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));

    println!("Files in torrent:");
    for (index, file) in sorted.iter().enumerate() {
        let marker = if is_likely_video(&file.path) { "*" } else { " " };
        let already_selected = if file.selected == 1 { " [preselected]" } else { "" };
        println!(
            "  {:>2}. [{}] {} ({}){}",
            index + 1,
            marker,
            file.path,
            human_size(file.bytes),
            already_selected
        );
    }
    println!();
    println!("* marks likely video files.");
    println!("Enter indexes/ranges (example: 1,3-5), 'all', or press Enter for default video files.");
    print!("Selection: ");
    io::stdout().flush()?;

    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let input = input.trim();

    if input.is_empty() {
        let defaults = sorted
            .iter()
            .filter(|f| is_likely_video(&f.path))
            .map(|f| f.id)
            .collect::<Vec<_>>();
        if defaults.is_empty() {
            return Ok(sorted.iter().map(|f| f.id).collect());
        }
        return Ok(defaults);
    }

    if input.eq_ignore_ascii_case("all") {
        return Ok(sorted.iter().map(|f| f.id).collect());
    }

    let indexes = parse_index_expression(input, sorted.len())?;
    let ids = indexes
        .iter()
        .map(|i| sorted[*i - 1].id)
        .collect::<Vec<i64>>();
    if ids.is_empty() {
        return Err(SelectionError::InvalidInput(
            "Selection did not contain any valid files.".to_string(),
        ));
    }
    Ok(ids)
}

fn parse_index_expression(input: &str, max: usize) -> Result<Vec<usize>, SelectionError> {
    let mut seen = HashSet::new();
    let mut values = Vec::new();

    for raw in input.split(',') {
        let part = raw.trim();
        if part.is_empty() {
            continue;
        }

        if let Some((start_raw, end_raw)) = part.split_once('-') {
            let start = parse_index(start_raw.trim(), max)?;
            let end = parse_index(end_raw.trim(), max)?;
            if start > end {
                return Err(SelectionError::InvalidInput(format!(
                    "Invalid range '{part}' (start is greater than end)."
                )));
            }
            for idx in start..=end {
                if seen.insert(idx) {
                    values.push(idx);
                }
            }
            continue;
        }

        let idx = parse_index(part, max)?;
        if seen.insert(idx) {
            values.push(idx);
        }
    }

    Ok(values)
}

fn parse_index(value: &str, max: usize) -> Result<usize, SelectionError> {
    let parsed = value.parse::<usize>().map_err(|_| {
        SelectionError::InvalidInput(format!("'{value}' is not a valid file index."))
    })?;
    if parsed == 0 || parsed > max {
        return Err(SelectionError::InvalidInput(format!(
            "Index '{parsed}' is out of range 1..={max}."
        )));
    }
    Ok(parsed)
}

fn is_likely_video(path: &str) -> bool {
    path.rsplit('.')
        .next()
        .map(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "mkv" | "mp4" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "ts" | "m2ts"
            )
        })
        .unwrap_or(false)
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} {}", UNITS[unit])
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}
