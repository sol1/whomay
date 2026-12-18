//! Runtime facts about connectors: whether a binary can be found, what
//! version it answers with, and which of a system's environment settings
//! the server carries. What each connector needs is the catalogue in
//! `whomay_db::connectors`; this module only checks the machine against it.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

/// Where a binary named in a system's config would run from: the path
/// itself when it has a directory part, else the first match on `PATH`.
pub fn find_binary(binary: &str) -> Option<PathBuf> {
    find_binary_in(binary, std::env::var_os("PATH").as_deref())
}

fn find_binary_in(binary: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    if binary.is_empty() {
        return None;
    }
    let given = Path::new(binary);
    if given.components().count() > 1 {
        return given.is_file().then(|| given.to_path_buf());
    }
    std::env::split_paths(path?)
        .map(|dir| dir.join(binary))
        .find(|candidate| candidate.is_file())
}

static VERSIONS: LazyLock<Mutex<HashMap<PathBuf, Option<String>>>> =
    LazyLock::new(Default::default);

/// What `--version` prints, reduced to the version itself. Cached for the
/// life of the process: binaries do not change under a running server.
pub async fn version(path: &Path) -> Option<String> {
    let cached = VERSIONS
        .lock()
        .ok()
        .and_then(|cache| cache.get(path).cloned());
    if let Some(known) = cached {
        return known;
    }
    let probed = probe_version(path).await;
    if let Ok(mut cache) = VERSIONS.lock() {
        cache.insert(path.to_path_buf(), probed.clone());
    }
    probed
}

async fn probe_version(path: &Path) -> Option<String> {
    let run = tokio::process::Command::new(path).arg("--version").output();
    let output = tokio::time::timeout(Duration::from_secs(5), run)
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    parse_version(text.lines().next()?)
}

/// `baton-slack version 0.4.0` becomes `0.4.0`; a line in any other shape
/// is kept whole.
pub fn parse_version(line: &str) -> Option<String> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let version = line.rsplit(" version ").next().unwrap_or(line);
    Some(version.trim_start_matches('v').to_string())
}

/// The `BATON_*` names the server's environment carries under a prefix,
/// without the prefix and sorted. Names only: values never leave the
/// process.
pub fn env_names(prefix: &str) -> Vec<String> {
    crate::baton_env(prefix)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_name_is_looked_up_on_path_and_a_path_is_taken_as_is() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("whomay-catalog-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("baton-fake");
        std::fs::write(&bin, "#!/bin/sh\n").unwrap();
        let path = std::env::join_paths([dir.clone()]).unwrap();

        assert_eq!(find_binary_in("baton-fake", Some(&path)), Some(bin.clone()));
        assert_eq!(find_binary_in("baton-missing", Some(&path)), None);
        assert_eq!(
            find_binary_in(bin.to_str().unwrap(), None),
            Some(bin.clone())
        );
        assert_eq!(
            find_binary_in(dir.join("nope").to_str().unwrap(), Some(&path)),
            None
        );
        assert_eq!(find_binary_in("", Some(&path)), None);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn versions_are_reduced_to_the_number() {
        assert_eq!(
            parse_version("baton-slack version 0.4.0\n").as_deref(),
            Some("0.4.0")
        );
        assert_eq!(parse_version("v1.2.3").as_deref(), Some("1.2.3"));
        assert_eq!(
            parse_version("something else").as_deref(),
            Some("something else")
        );
        assert_eq!(parse_version("   "), None);
    }
}
