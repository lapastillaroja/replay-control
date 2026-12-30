use crate::components::status_message::StatusMessage;
use leptos::prelude::*;
use leptos_router::components::A;
use server_fn::ServerFnError;

use crate::components::device_only_notice::DeviceOnlyNotice;
use crate::i18n::{Key, t, use_i18n};
use crate::server_fns;

#[component]
pub fn NfsPage() -> impl IntoView {
    let i18n = use_i18n();
    let nfs = Resource::new_blocking(|| (), |_| server_fns::get_nfs_config());
    let host_kind = Resource::new_blocking(|| (), |_| server_fns::get_host_kind());

    view! {
        <div class="page settings-page">
            <div class="rom-header">
                <A href="/settings" attr:class="back-btn">
                    {move || t(i18n.locale.get(), Key::GamesBack)}
                </A>
                <h2 class="page-title">{move || t(i18n.locale.get(), Key::NfsTitle)}</h2>
            </div>

            <Suspense fallback=move || view! { <div class="loading">{move || t(i18n.locale.get(), Key::CommonLoading)}</div> }>
                {move || Suspend::new(async move {
                    if !host_kind.await.map(|host| host.is_replayos()).unwrap_or(false) {
                        return Ok::<_, ServerFnError>(view! { <DeviceOnlyNotice /> }.into_any());
                    }
                    let config = nfs.await?;
                    Ok::<_, ServerFnError>(view! { <NfsForm config /> }.into_any())
                })}
            </Suspense>
        </div>
    }
}

#[component]
fn NfsForm(config: server_fns::NfsConfig) -> impl IntoView {
    let i18n = use_i18n();

    let server = RwSignal::new(config.server);
    let share = RwSignal::new(config.share);
    let version = RwSignal::new(config.version);

    let saving = RwSignal::new(false);
    let status = RwSignal::new(Option::<(bool, String)>::None);

    let on_save = move |_| {
        saving.set(true);
        status.set(None);
        let server = server.get();
        let share = share.get();
        let version = version.get();

        leptos::task::spawn_local(async move {
            match server_fns::save_nfs_config(server, share, version).await {
                Ok(msg) => {
                    let locale = use_i18n().locale.get_untracked();
                    status.set(Some((
                        true,
                        format!("{}: {msg}", t(locale, Key::SettingsSaved)),
                    )));
                }
                Err(e) => {
                    status.set(Some((false, e.to_string())));
                }
            }
            saving.set(false);
        });
    };

    view! {
        <div class="settings-form">
            <div class="form-field">
                <label for="nfs-server" class="form-label">{move || t(i18n.locale.get(), Key::NfsServer)}</label>
                <input type="text"
                    id="nfs-server" class="form-input"
                    bind:value=server
                    placeholder="192.168.1.100 or hostname"
                />
            </div>

            <div class="form-field">
                <label for="nfs-share" class="form-label">{move || t(i18n.locale.get(), Key::NfsShare)}</label>
                <input type="text"
                    id="nfs-share" class="form-input"
                    bind:value=share
                    placeholder="/export/share"
                />
            </div>

            <div class="form-field">
                <label for="nfs-version" class="form-label">{move || t(i18n.locale.get(), Key::NfsVersion)}</label>
                <select id="nfs-version" class="form-input" bind:value=version>
                    <option value="4">"NFSv4"</option>
                    <option value="3">"NFSv3"</option>
                </select>
            </div>

            <StatusMessage status=status />

            <p class="form-hint">{move || t(i18n.locale.get(), Key::SettingsReplayRestartWarning)}</p>

            <button
                class="form-btn"
                on:click=on_save
                disabled=move || saving.get()
            >
                {move || {
                    let locale = i18n.locale.get();
                    if saving.get() { t(locale, Key::SettingsRestarting) } else { t(locale, Key::SettingsSaveRestart) }
                }}
            </button>
        </div>
    }
}
