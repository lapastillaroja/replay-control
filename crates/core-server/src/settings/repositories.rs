//! Synchronize only repository files explicitly managed by Replay Control.
use std::fs;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::Path;
use std::sync::Mutex;

use replay_control_core::error::{Error, Result};
use replay_control_core::update::UpdateChannel;

use super::{SettingsStore, write_update_channel};
use crate::config::write_atomic;

const APT: &str = "/etc/apt/sources.list.d/replay-control.sources";
const DNF: &str = "/etc/yum.repos.d/replay-control.repo";
const MARKER: &str = "# Managed by Replay Control install.sh";
const REPO_MARKER: &str = "# Managed by Replay Control";
static CHANNEL_LOCK: Mutex<()> = Mutex::new(());

struct Repository<'a> {
    path: &'a Path,
    original: String,
    field: Range<usize>,
    channel: UpdateChannel,
    apt: bool,
}

impl<'a> Repository<'a> {
    fn read(path: &'a Path) -> Result<Option<Self>> {
        let metadata = match fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::io(path, e)),
        };
        if !metadata.is_file() {
            return Ok(None);
        }
        let original = fs::read_to_string(path).map_err(|e| Error::io(path, e))?;
        if !matches!(original.lines().next(), Some(MARKER | REPO_MARKER)) {
            return Ok(None);
        }
        let apt = path.extension().is_some_and(|ext| ext == "sources");
        let invalid = || {
            Error::Other(format!(
                "Invalid managed repository. Check {}",
                path.display()
            ))
        };
        let (section, key) = if apt {
            (original.as_str(), "Suites: ")
        } else {
            let (public, insiders) = original
                .split_once("\n[replay-control-insiders]")
                .ok_or_else(invalid)?;
            if !public.contains("\n[replay-control-public]\n")
                || !public.lines().any(|line| line == "enabled=1")
                || insiders.contains("\n[")
            {
                return Err(invalid());
            }
            (insiders, "enabled=")
        };
        let mut values = section.lines().filter_map(|line| line.strip_prefix(key));
        let value = values.next().ok_or_else(invalid)?;
        let offset = original.len() - section.len()
            + section.find(&format!("\n{key}")).ok_or_else(invalid)?
            + 1
            + key.len();
        if values.next().is_some() {
            return Err(invalid());
        }
        let channel = match (apt, value) {
            (true, "public") | (false, "0") => UpdateChannel::Stable,
            (true, "public insiders") | (false, "1") => UpdateChannel::Insiders,
            _ => return Err(invalid()),
        };
        let field = offset..offset + value.len();
        Ok(Some(Self {
            path,
            original,
            field,
            channel,
            apt,
        }))
    }

    fn apply(&self, channel: UpdateChannel) -> Result<bool> {
        let replacement = match (self.apt, channel.early_access()) {
            (true, false) => "public",
            (true, true) => "public insiders",
            (false, false) => "0",
            (false, true) => "1",
        };
        if &self.original[self.field.clone()] == replacement {
            return Ok(false);
        }
        let mut updated = self.original.clone();
        updated.replace_range(self.field.clone(), replacement);
        write_atomic(self.path, updated.as_bytes())?;
        Ok(true)
    }
}

fn managed(store: &SettingsStore) -> Result<Option<Repository<'static>>> {
    if store.dir() != Path::new("/etc/replay-control")
        || std::env::var_os("REPLAY_CONTROL_PACKAGED").is_none()
    {
        return Ok(None);
    }
    for path in [APT, DNF] {
        if let Some(repo) = Repository::read(Path::new(path))? {
            return Ok(Some(repo));
        }
    }
    Ok(None)
}

pub fn initialize(store: &SettingsStore, active: bool) -> Result<()> {
    let _guard = CHANNEL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let repo = managed(store)?;
    let settings = store.load();
    let configured = settings
        .configured_update_channel()
        .and_then(UpdateChannel::parse);
    let requested = configured.unwrap_or_else(|| {
        UpdateChannel::preferences(
            repo.as_ref().is_some_and(|r| r.channel.early_access()),
            env!("CARGO_PKG_VERSION_PRE").starts_with("beta."),
        )
    });
    let channel = requested.effective(active);
    if configured != Some(channel) {
        save_with_repository(store, channel, repo)?;
    } else if let Some(repo) = repo {
        repo.apply(channel)?;
    }
    Ok(())
}

pub fn save(store: &SettingsStore, channel: UpdateChannel) -> Result<()> {
    let _guard = CHANNEL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let repo = managed(store)?;
    save_with_repository(store, channel, repo)
}

fn save_with_repository(
    store: &SettingsStore,
    channel: UpdateChannel,
    repo: Option<Repository<'_>>,
) -> Result<()> {
    let Some(repo) = repo else {
        return write_update_channel(store, channel);
    };
    let changed = repo.apply(channel)?;
    if let Err(error) = write_update_channel(store, channel) {
        if changed {
            write_atomic(repo.path, repo.original.as_bytes())?;
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::read_update_channel;
    use std::os::unix::fs::symlink;
    use tempfile::tempdir;

    #[test]
    fn switching_preserves_keys_and_keeps_public_enabled() {
        let dir = tempdir().unwrap();
        let store = SettingsStore::new(dir.path());
        for (ext, template, public, early) in [
            (
                "sources",
                "# Managed by Replay Control install.sh\nSuites: {}\nSigned-By:\n key\n",
                "public",
                "public insiders",
            ),
            (
                "repo",
                "# Managed by Replay Control\n[replay-control-public]\nenabled=1\ngpgcheck=1\n[replay-control-insiders]\nenabled={}\ngpgcheck=1\n",
                "0",
                "1",
            ),
        ] {
            let path = dir.path().join(format!("replay-control.{ext}"));
            fs::write(&path, template.replace("{}", public)).unwrap();
            for (channel, expected) in [
                (UpdateChannel::Insiders, early),
                (UpdateChannel::InsidersBeta, early),
                (UpdateChannel::Beta, public),
                (UpdateChannel::Stable, public),
            ] {
                save_with_repository(&store, channel, Repository::read(&path).unwrap()).unwrap();
                assert_eq!(read_update_channel(&store), channel);
                assert_eq!(
                    fs::read_to_string(&path).unwrap(),
                    template.replace("{}", expected)
                );
            }
        }
    }

    #[test]
    fn expiry_preserves_explicit_beta_consent() {
        let dir = tempdir().unwrap();
        let store = SettingsStore::new(dir.path());
        for (before, after) in [
            (UpdateChannel::Insiders, UpdateChannel::Stable),
            (UpdateChannel::InsidersBeta, UpdateChannel::Beta),
        ] {
            write_update_channel(&store, before).unwrap();
            initialize(&store, true).unwrap();
            assert_eq!(read_update_channel(&store), before);
            initialize(&store, false).unwrap();
            assert_eq!(read_update_channel(&store), after);
        }
    }

    #[test]
    fn failed_settings_write_restores_old_suite() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("test.sources");
        let original = format!("{MARKER}\nSuites: public insiders\n");
        fs::write(&path, &original).unwrap();
        let store = SettingsStore::new(&path);
        assert!(
            save_with_repository(
                &store,
                UpdateChannel::Insiders,
                Repository::read(&path).unwrap()
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(path).unwrap(), original);
    }

    #[test]
    fn ignores_custom_and_linked_files_and_rejects_ambiguous_sources() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("test.sources");
        fs::write(&path, "Suites: public").unwrap();
        assert!(Repository::read(&path).unwrap().is_none());
        fs::write(
            &path,
            format!("{MARKER}\nSuites: public\nSuites: public insiders\n"),
        )
        .unwrap();
        assert!(Repository::read(&path).is_err());
        let link = dir.path().join("link.sources");
        symlink(path, &link).unwrap();
        assert!(Repository::read(&link).unwrap().is_none());
    }
}
