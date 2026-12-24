use leptos::prelude::*;
use replay_control_core::insiders::Access;
use serde::{Deserialize, Serialize};

#[cfg(feature = "ssr")]
use crate::api::{ConfigEvent, interface};
#[cfg(feature = "ssr")]
use replay_control_core::auth::AuthRole;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct InsiderSettings {
    pub access: Access,
    pub can_manage: bool,
    pub standalone: bool,
}

#[server(prefix = "/sfn")]
pub async fn get_rc_insiders() -> Result<InsiderSettings, ServerFnError> {
    let state = super::app_state()?;
    let standalone = !state.host.is_replayos();
    Ok(InsiderSettings {
        access: state.insiders.status(),
        standalone,
        can_manage: !standalone
            && state.auth.cookie_policy.secure_attribute()
            && state.insiders.configured()
            && super::auth::current_auth_role(&state).await? == AuthRole::Admin,
    })
}

#[server(prefix = "/sfn")]
pub async fn select_interface(modern: bool) -> Result<bool, ServerFnError> {
    let state = super::app_state()?;
    Ok(interface::select(&state, modern))
}

#[server(prefix = "/sfn")]
pub async fn change_rc_insider_code(code: Option<String>) -> Result<bool, ServerFnError> {
    let state = super::app_state()?;
    if !get_rc_insiders().await?.can_manage {
        return Err(ServerFnError::new("Forbidden"));
    }
    let store = state.insiders.clone();
    let saved = tokio::task::spawn_blocking(move || store.replace(code.as_deref()).is_ok())
        .await
        .map_err(|_| ServerFnError::new("Cannot store RC Insider code"))?;
    if saved {
        let _ = state.events_tx.send(ConfigEvent::InsiderChanged {
            access: state.insiders.status(),
        });
    }
    Ok(saved)
}
