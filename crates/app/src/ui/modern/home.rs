use std::{cmp::Reverse, collections::HashMap};

use crate::{
    components::{confirm_dialog::use_confirm_dialog, now_playing_bar::SaveStateRevision},
    hooks::{use_launch_control, use_now_playing},
    i18n::{Key, t, tf, use_i18n},
    pages::home::SystemGrid,
    server_fns::{self, GameRef, PlaytimeAvailability, SaveStateSlotStatus, SystemSummary},
    types::NowPlayingState,
};
use leptos::prelude::*;
use replay_control_core::replay_api::ReplayApiStatus;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    Name,
    Time,
    Favorites,
}

#[cfg(feature = "hydrate")]
const ORDER_KEY: &str = "replay_home_system_order";

#[cfg(feature = "hydrate")]
impl Order {
    fn saved() -> Option<Self> {
        let storage = web_sys::window()?.local_storage().ok()??;
        match storage.get_item(ORDER_KEY).ok()??.as_str() {
            "time" => Some(Self::Time),
            "favorites" => Some(Self::Favorites),
            _ => None,
        }
    }

    fn remember(self) {
        if let Ok(Some(storage)) = window().local_storage() {
            let _ = match self {
                Self::Name => storage.remove_item(ORDER_KEY),
                Self::Time => storage.set_item(ORDER_KEY, "time"),
                Self::Favorites => storage.set_item(ORDER_KEY, "favorites"),
            };
        }
    }
}

type Scores = HashMap<String, u64>;

async fn scores(order: Order) -> Result<Scores, Key> {
    let mut scores = Scores::new();
    match order {
        Order::Name => (),
        Order::Time => {
            let summary = server_fns::get_library_playtime()
                .await
                .map_err(|_| Key::PlaytimeUnavailable)?;
            if summary.availability != PlaytimeAvailability::Tracked {
                return Err(Key::PlaytimeUnavailable);
            }
            scores.extend(
                summary
                    .systems
                    .into_iter()
                    .map(|item| (item.system, item.seconds)),
            );
        }
        Order::Favorites => {
            for item in server_fns::get_favorites()
                .await
                .map_err(|_| Key::CommonError)?
            {
                *scores.entry(item.fav.game.system).or_default() += 1;
            }
        }
    }
    Ok(scores)
}

fn sort_systems(systems: &mut [SystemSummary], scores: &Scores) {
    systems.sort_by_cached_key(|item| {
        (
            item.game_count == 0,
            Reverse(scores.get(&item.folder_name).copied().unwrap_or_default()),
            item.display_name.to_lowercase(),
        )
    });
}

#[component]
pub fn SystemDirectory(systems: Vec<SystemSummary>) -> impl IntoView {
    let i18n = use_i18n();
    let sort = Action::new(|order: &Order| {
        let order = *order;
        async move { scores(order).await.map(|scores| (order, scores)) }
    });
    #[cfg(feature = "hydrate")]
    Effect::new(move |_| {
        if let Some(order) = Order::saved() {
            sort.dispatch(order);
        }
    });
    let result = sort.value();
    let pending = sort.pending();
    let active = move || {
        result
            .read()
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map_or(Order::Name, |(order, _)| *order)
    };
    let error = move || {
        result
            .read()
            .as_ref()
            .and_then(|r| r.as_ref().err().copied())
            .map(|key| t(i18n.locale.get(), key))
    };
    let grid = move || {
        let mut systems = systems.clone();
        let result = result.read();
        let empty = Scores::new();
        let scores = match result.as_ref() {
            Some(Ok((_, scores))) => scores,
            _ => &empty,
        };
        sort_systems(&mut systems, scores);
        view! { <SystemGrid systems /> }
    };
    let select = move |order: Order| {
        #[cfg(feature = "hydrate")]
        order.remember();
        sort.dispatch(order);
    };
    let button = move |order, key, icon| {
        let label = move || t(i18n.locale.get(), key);
        view! {
            <button title=label aria-label=label aria-pressed=move || (active()==order).to_string()
                disabled=pending on:click=move |_| select(order)>{icon}</button>
        }
    };
    view! {
        <div class="section-header">
            <h2 class="section-title">{move || t(i18n.locale.get(), Key::CommonSystems)}</h2>
            <div class="system-order">
                {button(Order::Name,Key::HomeSortName,"A↓")}
                {button(Order::Time,Key::HomeSortTime,"◷")}
                {button(Order::Favorites,Key::HomeSortFavorites,"★")}
            </div>
        </div>
        <span role="status">{error}</span>
        {grid}
    }
}

fn newest_saves(mut slots: Vec<SaveStateSlotStatus>) -> Vec<SaveStateSlotStatus> {
    slots.retain(|save| save.modified_unix_secs.is_some());
    slots.sort_by_key(|save| Reverse(save.modified_unix_secs));
    slots.truncate(3);
    slots
}

#[cfg(feature = "hydrate")]
const SAVE_SLOTS_KEY: &str = "replay_show_save_slots";

#[cfg(feature = "hydrate")]
fn show_save_slots() -> bool {
    window()
        .local_storage()
        .ok()
        .flatten()
        .and_then(|storage| storage.get_item(SAVE_SLOTS_KEY).ok().flatten())
        .as_deref()
        != Some("false")
}

#[component]
pub fn SaveSlotPreference() -> impl IntoView {
    let i18n = use_i18n();
    let enabled = RwSignal::new(true);
    #[cfg(feature = "hydrate")]
    Effect::new(move |_| enabled.set(show_save_slots()));
    let toggle = move |event| {
        let checked = event_target_checked(&event);
        #[cfg(feature = "hydrate")]
        if let Ok(Some(storage)) = window().local_storage() {
            let _ = if checked {
                storage.remove_item(SAVE_SLOTS_KEY)
            } else {
                storage.set_item(SAVE_SLOTS_KEY, "false")
            };
        }
        enabled.set(checked);
    };
    view! {
        <label class="save-slot-preference">
            <input type="checkbox" prop:checked=move || enabled.get() on:change=toggle />
            {move || t(i18n.locale.get(),Key::ShowFeaturedSaves)}
        </label>
    }
}

#[component]
pub fn FeaturedActions(
    game: GameRef,
    api: RwSignal<ReplayApiStatus>,
    revision: SaveStateRevision,
) -> impl IntoView {
    let i18n = use_i18n();
    let dialog = use_confirm_dialog();
    let now = use_now_playing();
    let name = StoredValue::new(
        game.display_name
            .unwrap_or_else(|| game.rom_filename.clone()),
    );
    let path = StoredValue::new(game.rom_path);
    let system = StoredValue::new(game.system);
    let filename = StoredValue::new(game.rom_filename);
    let launch = use_launch_control(system, filename, path, name);
    let connected = Memo::new(move |_| api.read().is_active());
    let playing = move || matches!(&*now.read(), NowPlayingState::Playing {system: current,filename: file,..} if *current == system.get_value() && *file == filename.get_value());
    let enabled = RwSignal::new(true);
    #[cfg(feature = "hydrate")]
    Effect::new(move |_| enabled.set(show_save_slots()));
    let target = (system.get_value(), filename.get_value());
    let slots = Resource::new_blocking(
        move || (connected.get() && enabled.get(), revision.0.get()),
        move |(active, _)| {
            let (system, filename) = target.clone();
            async move {
                if !active {
                    return Vec::new();
                }
                newest_saves(
                    server_fns::get_save_state_slots(system, filename)
                        .await
                        .unwrap_or_default(),
                )
            }
        },
    );
    let resume = Action::new(move |slot: &u8| server_fns::resume_game(path.get_value(), *slot));
    let disabled = move || {
        launch.launching.get() || resume.pending().get() || launch.restriction.get().is_some()
    };
    let play_label = move || {
        t(
            i18n.locale.get(),
            if launch.launching.get() {
                Key::GameDetailLaunching
            } else {
                Key::GameDetailLaunch
            },
        )
    };
    let error = move || {
        if let Some(reason) = launch.restriction.get() {
            return Some(reason);
        }
        if launch.launch_failed.get() {
            return Some(t(i18n.locale.get(), Key::GameDetailLaunchError).into());
        }
        resume
            .value()
            .read()
            .as_ref()
            .filter(|r| r.is_err())
            .map(|_| t(i18n.locale.get(), Key::HomeResumeError).into())
    };
    let save_button = move |save: SaveStateSlotStatus| {
        let slot = save.slot;
        let preview = save.preview_url.map(|url| {
            format!(
                "{url}&modified={}",
                save.modified_unix_secs.unwrap_or_default()
            )
        });
        let label = move || format!("{} {slot}", t(i18n.locale.get(), Key::SaveStatesSlot));
        let load = move |_| {
            let locale = i18n.locale.get_untracked();
            let target = format!(
                "{} · {} {slot}",
                name.get_value(),
                t(locale, Key::SaveStatesSlot)
            );
            dialog.confirm(
                t(locale, Key::SaveStatesLoadTitle),
                tf(locale, Key::SaveStatesLoadBody, &[&target]),
                t(locale, Key::SaveStatesLoad),
                false,
                Callback::new(move |()| {
                    resume.dispatch(slot);
                }),
            );
        };
        view! {
            <button class="resume-slot" aria-label=label disabled=disabled on:click=load title=move || t(i18n.locale.get(),Key::SaveStatesLoad)>
                {preview.map(|url| view! { <img src=url alt="" /> })}
                <span><span class="slot-text">"▶ "{move || t(i18n.locale.get(),Key::SaveStatesSlot)}" "</span>{slot}</span>
            </button>
        }
    };
    view! {
        <Show when=move || connected.get()>
            <div class="featured-actions">
                <Show when=move || !playing()>
                    <button class="game-action-launch" disabled=disabled title=play_label aria-label=play_label on:click=move |_| launch.on_launch.run(())>
                        <span aria-hidden="true">"▶"</span><span class="launch-label">{play_label}</span>
                    </button>
                </Show>
                <Suspense>{move || slots.get().map(|items| items.into_iter().map(save_button).collect_view())}</Suspense>
                <span role="status">{error}</span>
            </div>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_sort_by_score_then_name_including_unplayed_systems() {
        let mut systems = ["alpha", "Zulu", "Beta", "Delta", "Arcade"].map(|name| SystemSummary {
            display_name: name.into(),
            folder_name: name.into(),
            manufacturer: String::new(),
            category: String::new(),
            game_count: usize::from(name != "Arcade"),
            total_size_bytes: 0,
        });
        let scores = Scores::from([
            ("Zulu".into(), 10),
            ("Delta".into(), 10),
            ("Arcade".into(), 100),
        ]);
        sort_systems(&mut systems, &scores);
        assert_eq!(
            systems.each_ref().map(|s| s.display_name.as_str()),
            ["Delta", "Zulu", "alpha", "Beta", "Arcade"]
        );
        sort_systems(&mut systems, &Scores::new());
        assert_eq!(
            systems.each_ref().map(|s| s.display_name.as_str()),
            ["alpha", "Beta", "Delta", "Zulu", "Arcade"]
        );
    }

    #[test]
    fn saves_skip_empty_slots_and_show_three_newest() {
        let slots = [None, Some(4), Some(3), Some(1), Some(6)]
            .into_iter()
            .enumerate()
            .map(|(index, modified_unix_secs)| SaveStateSlotStatus {
                slot: index as u8 + 1,
                modified_unix_secs,
                preview_url: None,
            })
            .collect();
        assert_eq!(
            newest_saves(slots)
                .iter()
                .map(|s| s.slot)
                .collect::<Vec<_>>(),
            [5, 2, 3]
        );
    }
}
