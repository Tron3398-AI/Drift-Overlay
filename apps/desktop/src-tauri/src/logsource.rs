use std::{
    cmp::Reverse,
    env, fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[tauri::command]
pub fn detect_log_files(launcher: Option<String>) -> Vec<String> {
    existing_log_paths(launcher.as_deref())
        .into_iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

pub fn best_log_file_for_launcher(launcher: &str) -> Option<PathBuf> {
    existing_log_paths(Some(launcher)).into_iter().next()
}

fn existing_log_paths(launcher: Option<&str>) -> Vec<PathBuf> {
    let mut paths = candidate_log_paths(launcher)
        .into_iter()
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();
    paths.sort_by_key(|path| Reverse(modified_at(path)));
    paths.dedup();
    paths
}

fn candidate_log_paths(launcher: Option<&str>) -> Vec<PathBuf> {
    let mut paths = match launcher {
        Some("lunar") => lunar_latest_logs(),
        Some("official") => minecraft_latest_log_path().into_iter().collect(),
        Some("prism") => instance_launcher_logs("PrismLauncher"),
        Some("multimc") => instance_launcher_logs("MultiMC"),
        Some("other") | Some("") => Vec::new(),
        Some(_) => Vec::new(),
        None => {
            let mut all = lunar_latest_logs();
            all.extend(minecraft_latest_log_path());
            all.extend(instance_launcher_logs("PrismLauncher"));
            all.extend(instance_launcher_logs("MultiMC"));
            all
        }
    };

    paths.sort();
    paths.dedup();
    paths
}

fn instance_launcher_logs(directory_name: &str) -> Vec<PathBuf> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    let mut roots = Vec::new();

    #[cfg(target_os = "macos")]
    {
        let support = home.join("Library").join("Application Support");
        roots.push(support.join(directory_name).join("instances"));
    }

    #[cfg(target_os = "windows")]
    if let Some(app_data) = env::var_os("APPDATA").map(PathBuf::from) {
        roots.push(app_data.join(directory_name).join("instances"));
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let directory_name = if directory_name == "MultiMC" {
            "multimc"
        } else {
            directory_name
        };
        roots.push(
            home.join(".local")
                .join("share")
                .join(directory_name)
                .join("instances"),
        );
    }

    roots.into_iter().flat_map(instance_logs_in).collect()
}

fn instance_logs_in(root: PathBuf) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .flat_map(|entry| {
            let instance = entry.path();
            [
                instance.join(".minecraft/logs/latest.log"),
                instance.join("minecraft/logs/latest.log"),
            ]
        })
        .collect()
}

fn modified_at(path: &Path) -> SystemTime {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

fn lunar_latest_logs() -> Vec<PathBuf> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };

    let profiles_dir = home.join(".lunarclient").join("profiles");
    let Ok(entries) = fs::read_dir(profiles_dir) else {
        return Vec::new();
    };

    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("logs").join("latest.log"))
        .collect()
}

fn minecraft_latest_log_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        env::var_os("APPDATA")
            .map(PathBuf::from)
            .map(|base| base.join(".minecraft").join("logs").join("latest.log"))
    }

    #[cfg(target_os = "macos")]
    {
        home_dir().map(|home| {
            home.join("Library")
                .join("Application Support")
                .join("minecraft")
                .join("logs")
                .join("latest.log")
        })
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        home_dir().map(|home| home.join(".minecraft").join("logs").join("latest.log"))
    }
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_filter_only_returns_that_launchers_candidates() {
        assert!(candidate_log_paths(Some("other")).is_empty());
        assert!(candidate_log_paths(Some("unknown")).is_empty());

        let official = candidate_log_paths(Some("official"));
        assert!(official.len() <= 1);
        if let Some(path) = official.first() {
            assert_eq!(
                path.file_name().and_then(|value| value.to_str()),
                Some("latest.log")
            );
            assert_eq!(
                path.parent()
                    .and_then(Path::file_name)
                    .and_then(|value| value.to_str()),
                Some("logs")
            );
        }
    }

    #[test]
    fn all_launchers_include_official_candidate() {
        let all = candidate_log_paths(None);
        if let Some(official) = minecraft_latest_log_path() {
            assert!(all.contains(&official));
        }
    }
}
