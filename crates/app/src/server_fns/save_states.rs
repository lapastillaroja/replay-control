use super::*;

#[cfg(feature = "ssr")]
use replay_control_core_server::save_states::list_save_state_files;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveStateSlotStatus {
    pub slot: u8,
    pub modified_unix_secs: Option<u64>,
    pub preview_url: Option<String>,
}

#[server(prefix = "/sfn")]
pub async fn get_save_state_slots(
    system: String,
    rom_filename: String,
) -> Result<Vec<SaveStateSlotStatus>, ServerFnError> {
    let state = super::app_state()?;
    let saves_dir = state.replay_data_storage().saves_dir();
    let scan_system = system.clone();
    let scan_filename = rom_filename.clone();
    let files = tokio::task::spawn_blocking(move || {
        list_save_state_files(&saves_dir, &scan_system, &scan_filename)
    })
    .await
    .map_err(|e| ServerFnError::new(format!("Save state scan failed: {e}")))?;

    let mut slots: Vec<SaveStateSlotStatus> = (1..=18)
        .map(|slot| SaveStateSlotStatus {
            slot,
            modified_unix_secs: None,
            preview_url: None,
        })
        .collect();
    for file in files {
        if let Some(status) = slots.get_mut(usize::from(file.slot.saturating_sub(1))) {
            status.modified_unix_secs = Some(file.modified_unix_secs);
            if file.has_preview {
                status.preview_url = Some(format!(
                    "/save-state-preview?system={}&rom_filename={}&slot={}",
                    urlencoding::encode(&system),
                    urlencoding::encode(&rom_filename),
                    file.slot
                ));
            }
        }
    }
    Ok(slots)
}

#[cfg(feature = "ssr")]
use replay_control_core_server::{launch::launch_parts, replay_api::StatusResponse};
#[cfg(feature = "ssr")]
use tokio::time::{Duration, sleep, timeout};

#[cfg(feature = "ssr")]
fn playing_target(status: &StatusResponse, system: &str, file: &str) -> bool {
    status.system.as_deref() == Some(system)
        && status.game_file.as_deref().is_some_and(|current| {
            current == file
                || current
                    .split_once("/roms/")
                    .is_some_and(|(_, path)| path.split_once('/') == Some((system, file)))
        })
}

#[server(prefix = "/sfn")]
pub async fn resume_game(rom_path: String, slot: u8) -> Result<(), ServerFnError> {
    let state = super::app_state()?;
    super::require_storage_mutation_allowed(&state, "load saved games").await?;
    let api = super::require_active_replay_api(&state, "load saved games")?;
    let (system, file) =
        launch_parts(&rom_path).map_err(|e| super::to_user_error("Invalid ROM path", e))?;
    let filename = file.rsplit('/').next().unwrap_or(file);
    let slots = get_save_state_slots(system.into(), filename.into()).await?;
    if !slots
        .iter()
        .any(|save| save.slot == slot && save.modified_unix_secs.is_some())
    {
        return Err(ServerFnError::new("Save slot unavailable"));
    }

    // RePlayOS load_state targets the running game, not a ROM path.
    let client = api.client();
    let status = client
        .get_status()
        .await
        .map_err(|e| super::to_user_error("Cannot verify running game", e))?;
    if !playing_target(&status, system, file) {
        super::launch_game(rom_path.clone(), String::new()).await?;
        timeout(Duration::from_secs(15), async {
            loop {
                sleep(Duration::from_millis(400)).await;
                if client
                    .get_status()
                    .await
                    .is_ok_and(|s| playing_target(&s, system, file))
                {
                    break;
                }
            }
        })
        .await
        .map_err(|_| ServerFnError::new("Game did not start in time"))?;
    }
    super::send_replay_player_command(super::ReplayPlayerCommand::LoadState { slot }).await
}

#[cfg(all(test, feature = "ssr"))]
mod tests {
    use super::*;

    #[test]
    fn resume_requires_matching_system_folder_and_rom() {
        let mut status = StatusResponse {
            system: Some("snes".into()),
            game_file: Some("/media/nfs/roms/snes/USA/game.sfc".into()),
            ..Default::default()
        };
        assert!(playing_target(&status, "snes", "USA/game.sfc"));
        assert!(!playing_target(&status, "snes", "game.sfc"));
        assert!(!playing_target(&status, "snes", "EU/game.sfc"));
        status.game_file = Some("USA/game.sfc".into());
        assert!(playing_target(&status, "snes", "USA/game.sfc"));
        assert!(!playing_target(&status, "nes", "USA/game.sfc"));
        assert!(!playing_target(
            &StatusResponse::default(),
            "snes",
            "USA/game.sfc"
        ));
    }
}
