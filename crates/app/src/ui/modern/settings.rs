use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_query_map};

use crate::components::update_banner::UpdateAvailableBanner;
use crate::hooks::use_focus_scroll;
use crate::i18n::{Key, Locale, t, use_i18n};
use crate::pages::settings::SettingsAccess;
use crate::pages::settings::{
    AccessSection, AppearanceSection, DeviceNetworkSection, LibraryGamesSection, ReplayOsSection,
    SECTION_ACCESS, SECTION_APPEARANCE, SECTION_DEVICE_NETWORK, SECTION_LIBRARY_GAMES,
    SECTION_REPLAYOS, SECTION_SYSTEM, SECTION_UPDATES, SECTIONS, SystemSection, UpdatesSection,
};
use crate::server_fns;
use crate::ui::InsiderSection;

fn panel(id: &str) -> AnyView {
    match id {
        SECTION_LIBRARY_GAMES => view! { <LibraryGamesSection /> }.into_any(),
        SECTION_DEVICE_NETWORK => view! { <DeviceNetworkSection /> }.into_any(),
        SECTION_ACCESS => view! { <AccessSection /> }.into_any(),
        SECTION_REPLAYOS => view! { <ReplayOsSection /> }.into_any(),
        SECTION_UPDATES => view! { <UpdatesSection /> }.into_any(),
        SECTION_SYSTEM => view! { <SystemSection /> }.into_any(),
        "settings-insiders" => view! { <InsiderSection /> }.into_any(),
        _ => view! { <AppearanceSection /> }.into_any(),
    }
}

fn search_terms(id: &str) -> &'static [Key] {
    match id {
        SECTION_APPEARANCE => &[
            Key::InterfaceTitle,
            Key::ShowFeaturedSaves,
            Key::MoreSkin,
            Key::MoreTextSize,
            Key::LocaleTitle,
        ],
        SECTION_LIBRARY_GAMES => &[
            Key::MoreMetadata,
            Key::SavedSearches,
            Key::SearchExclusions,
            Key::RegionTitle,
            Key::LanguageTitle,
            Key::MoreGithub,
            Key::StandaloneStorageLocation,
            Key::GameDetailManual,
        ],
        SECTION_DEVICE_NETWORK => &[Key::MoreWifi, Key::MoreNfs, Key::MoreHostname],
        SECTION_ACCESS => &[
            Key::SettingsPrivacy,
            Key::LoginTitle,
            Key::LoginLogout,
            Key::MorePassword,
            Key::AccessHttpsTitle,
            Key::AnalyticsTitle,
        ],
        SECTION_REPLAYOS => &[
            Key::LoginUserCodeLabel,
            Key::AccessManageReplayOs,
            Key::MoreRetroAchievements,
        ],
        SECTION_UPDATES => &[
            Key::SettingsChannel,
            Key::UpdateCheckButton,
            Key::UpdateShowBetas,
        ],
        SECTION_SYSTEM => &[
            Key::MoreLogs,
            Key::MoreStorage,
            Key::MoreDiskAvailable,
            Key::MoreEthernetIp,
            Key::MoreCpuTemperature,
            Key::MoreAvailableRam,
            Key::MoreUptime,
        ],
        _ => &[Key::RcCode],
    }
}

fn normalized(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn matches_section(locale: Locale, id: &str, title: Key, term: &str) -> bool {
    term.is_empty()
        || std::iter::once(title)
            .chain(search_terms(id).iter().copied())
            .any(|key| normalized(t(locale, key)).contains(term))
}

#[component]
fn SettingsShortcuts() -> impl IntoView {
    let i18n = use_i18n();
    let access = expect_context::<SettingsAccess>();
    let wifi = LocalResource::new(move || async move {
        let gate = access.await.ok()?;
        if !gate.on_replayos || !gate.admin_unlocked {
            return None;
        }
        Some(server_fns::get_wifi_config().await.ok()?.ssid)
    });
    let wifi_card = move || {
        let ssid = wifi.get().flatten()?;
        let locale = i18n.locale.get();
        let (title, detail) = if ssid.is_empty() {
            (t(locale, Key::WifiSetup), String::new())
        } else {
            (t(locale, Key::WifiConfigured), ssid)
        };
        Some(view! {
            <A href="/settings/wifi" attr:class="wifi-shortcut">
                <svg viewBox="0 0 24 24" width="26" height="26" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
                    <path d="M2 8Q12 0 22 8M5 12Q12 6 19 12M8 16Q12 12 16 16"/>
                    <circle cx="12" cy="20" r="1"/>
                </svg>
                <span>{title}</span>
                <strong>{detail}</strong>
                <span aria-hidden="true">"›"</span>
            </A>
        })
    };
    view! {
        <div class="settings-shortcuts">
            <UpdateAvailableBanner />
            <Suspense>{wifi_card}</Suspense>
        </div>
    }
}

#[component]
fn Overview(term: Memo<String>, target: Memo<String>) -> impl IntoView {
    let i18n = use_i18n();
    let visible = Memo::new(move |_| {
        let locale = i18n.locale.get();
        let term = term.read();
        SECTIONS.map(|(id, title)| matches_section(locale, id, title, &term))
    });
    let cards = SECTIONS
        .into_iter()
        .enumerate()
        .map(|(index, (id, _))| {
            let card = NodeRef::<leptos::html::Div>::new();
            use_focus_scroll(card, move || {
                target.read().as_str() == id && term.read().is_empty()
            });
            view! {
                <Show when=move || visible.read()[index]>
                    <div node_ref=card class="settings-content">{panel(id)}</div>
                </Show>
            }
        })
        .collect_view();
    view! {
        <div class="settings-overview">
            {cards}
            <Show when=move || !visible.read().contains(&true)>
                <p role="status">{move || t(i18n.locale.get(),Key::SearchNoResults)}</p>
            </Show>
        </div>
    }
}

#[component]
pub fn Settings() -> impl IntoView {
    let i18n = use_i18n();
    let search = RwSignal::new(String::new());
    let term = Memo::new(move |_| normalized(&search.read()));
    let placeholder = move || t(i18n.locale.get(), Key::SettingsFind);
    let query = use_query_map();
    let hash = use_location().hash;
    let target = Memo::new(move |_| {
        hash.read()
            .strip_prefix('#')
            .map(str::to_owned)
            .or_else(|| query.read().get("section"))
            .unwrap_or_default()
    });
    Effect::new(move || {
        target.track();
        search.set(String::new());
    });
    view! {
        <div class="page settings-page modern-settings">
            <div class="settings-heading">
                <h2 class="page-title">{move || t(i18n.locale.get(), Key::SettingsTitle)}</h2>
                <input type="search" class="form-input settings-find" placeholder=placeholder aria-label=placeholder bind:value=search />
            </div>
            <Show when=move || term.read().is_empty()>
                <SettingsShortcuts />
            </Show>
            <Overview term target />
        </div>
    }
}
