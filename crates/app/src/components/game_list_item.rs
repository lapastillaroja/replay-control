use crate::ui::modern::playlists::PlaylistButton;
use leptos::either::Either;
use leptos::prelude::*;
use leptos_router::components::A;
use replay_control_core::arcade_board::ArcadeBoard;

use crate::components::boxart_placeholder::BoxArtPlaceholder;
use crate::components::confirm_dialog::use_confirm_dialog;
use crate::hooks::{LaunchControl, use_launch_control};
use crate::i18n::{Key, t, tf, use_i18n};
use crate::server_fns;

#[derive(Clone, Copy)]
pub struct FavoriteChanges(pub RwSignal<u64>);

/// Unified game list row component used across search results, developer pages,
/// system ROM lists, and other game lists. Shows box art, game name, optional
/// system badge, genre/rating badges, a favorite toggle, and a launch button.
#[component]
pub fn GameListItem(
    system: String,
    rom_filename: String,
    display_name: String,
    rom_path: String,
    box_art_url: Option<String>,
    /// Show the system name (e.g., for cross-system lists like developer page).
    #[prop(default = false)]
    show_system: bool,
    #[prop(default = None)] actions: Option<AnyView>,
    #[prop(default = true)] show_favorite: bool,
    #[prop(default = false)] is_favorite: bool,
    #[prop(default = None)] genre: Option<String>,
    #[prop(default = None)] board: Option<ArcadeBoard>,
    #[prop(default = None)] rating: Option<f32>,
    #[prop(default = None)] driver_status: Option<String>,
    /// Pre-resolved system display name. When provided, avoids a server-side lookup.
    #[prop(default = None)]
    system_display: Option<String>,
) -> impl IntoView {
    let system = StoredValue::new(system);
    let rom_filename = StoredValue::new(rom_filename);
    let rom_path = StoredValue::new(rom_path);
    let row_label = StoredValue::new(display_name.clone());

    let game_href = StoredValue::new(format!(
        "/games/{}/{}",
        system.get_value(),
        urlencoding::encode(&rom_filename.get_value())
    ));

    let system_label = show_system.then(|| system_display.unwrap_or_else(|| system.get_value()));

    let i18n = use_i18n();
    let confirm_dialog = use_confirm_dialog();

    // Favorite toggle.
    let changes = use_context::<FavoriteChanges>();
    let complete = move |success: bool| {
        if success && let Some(changes) = changes {
            changes.0.update(|revision| *revision += 1);
        }
    };
    let is_fav = RwSignal::new(is_favorite);
    let on_toggle_fav = move |_| {
        if is_fav.get() {
            let locale = i18n.locale.get_untracked();
            confirm_dialog.confirm(
                t(locale, Key::GameDetailUnfavorite),
                tf(
                    locale,
                    Key::FavoritesRemoveConfirm,
                    &[&row_label.get_value()],
                ),
                t(locale, Key::GameDetailUnfavorite),
                true,
                Callback::new(move |()| {
                    is_fav.set(false);
                    let fav_filename =
                        format!("{}@{}.fav", system.get_value(), rom_filename.get_value());
                    leptos::task::spawn_local(async move {
                        let removed = server_fns::remove_favorite(
                            crate::page_library_key(),
                            fav_filename,
                            None,
                        )
                        .await
                        .is_ok();
                        is_fav.try_set(!removed);
                        complete(removed);
                    });
                }),
            );
            return;
        }
        is_fav.set(true);
        let sys = system.get_value();
        let rp = rom_path.get_value();
        leptos::task::spawn_local(async move {
            let added = server_fns::add_favorite(crate::page_library_key(), sys, rp, false)
                .await
                .is_ok();
            is_fav.try_set(added);
            complete(added);
        });
    };

    let actions = actions.unwrap_or_else(|| {
        // Launch state + handler from the shared hook. The <button> markup stays
        // inline below (a shared child component lost taps on iOS Safari after a
        // swipe-back); only the handler logic is shared.
        let LaunchControl {
            restriction,
            launching,
            launch_failed,
            on_launch,
        } = use_launch_control(system, rom_filename, rom_path, row_label);

        view! {
            <PlaylistButton system filename=rom_filename />
            <button
                type="button"
                class="game-action-launch game-list-launch-btn"
                class:game-list-launch-pending=move || launching.get()
                class:game-list-launch-error=move || launch_failed.get()
                disabled=move || launching.get() || restriction.get().is_some()
                title=move || restriction.get().unwrap_or_else(|| t(i18n.locale.get(), Key::GameDetailLaunch).to_string())
                aria-label=move || restriction.get().unwrap_or_else(|| t(i18n.locale.get(), Key::GameDetailLaunch).to_string())
                on:click=move |_| on_launch.run(())
            >
                <span class="game-action-icon">{"\u{25B6}"}</span>
            </button>
        }.into_any()
    });

    view! {
        <div class="game-list-item">
            <A href=game_href.get_value() attr:class="game-list-row-link">
                <span class="visually-hidden">{row_label.get_value()}</span>
            </A>

            {show_favorite.then(|| view! {
                <button
                    class="rom-fav-btn"
                    class:rom-fav-active=move || is_fav.get()
                    on:click=on_toggle_fav
                >
                    {move || if is_fav.get() { "\u{2605}" } else { "\u{2606}" }}
                </button>
            })}

            <GameListContent system=system.get_value() display_name box_art_url system_label
                genre board rating driver_status />
            {actions}
        </div>
    }
}

#[component]
pub(crate) fn GameListContent(
    system: String,
    display_name: String,
    system_label: Option<String>,
    #[prop(default = None)] box_art_url: Option<String>,
    #[prop(default = None)] genre: Option<String>,
    #[prop(default = None)] board: Option<ArcadeBoard>,
    #[prop(default = None)] rating: Option<f32>,
    #[prop(default = None)] driver_status: Option<String>,
    #[prop(default = None)] status: Option<AnyView>,
) -> impl IntoView {
    view! {
        <div class="rom-thumb-link">
            <div class="rom-thumb-frame">
                {if let Some(url) = box_art_url {
                    Either::Left(view! {
                        <img
                            class="rom-thumb"
                            src=url
                            loading="lazy"
                            width="56"
                            height="40"
                        />
                    })
                } else {
                    Either::Right(view! {
                        <div class="rom-thumb-placeholder">
                            <BoxArtPlaceholder system name=display_name.clone() size="list".to_string() />
                        </div>
                    })
                }}
            </div>
        </div>
        <div class="game-list-info">
            <div class="rom-name-row">
                <span class="rom-name">
                    {display_name}
                </span>
                {driver_status.as_ref().and_then(|status| {
                    // Only show the dot for non-Working statuses — "Working" is the
                    // default/expected state and showing a green dot for every working
                    // game adds noise without value.
                    let (class, title) = match status.as_str() {
                        "Working" => return None,
                        "Imperfect" => (
                            "driver-dot driver-dot-imperfect",
                            "Emulation: minor issues",
                        ),
                        "Preliminary" => (
                            "driver-dot driver-dot-preliminary",
                            "Emulation: not fully playable",
                        ),
                        _ => (
                            "driver-dot driver-dot-unknown",
                            "Emulation: unknown status",
                        ),
                    };
                    Some(view! { <span class=class title=title></span> })
                })}
            </div>
            <div class="game-list-badges">
                {system_label.map(|label| view! { <span class="game-list-system">{label}</span> })}
                {status}
                {board.map(|board| view! { <BoardBadge board/> })}
                {genre.filter(|g| !g.is_empty()).map(|genre| view! {
                    <span class="search-badge search-badge-genre">{genre}</span>
                })}
                {rating.filter(|&r| r > 0.0).map(|r| {
                    let label = format!("\u{2605} {:.1}", r);
                    view! { <span class="search-badge search-badge-rating">{label}</span> }
                })}
            </div>
        </div>
    }
}

#[component]
pub(crate) fn BoardBadge(board: ArcadeBoard) -> impl IntoView {
    let locale = use_i18n().locale;
    let title = move || {
        format!(
            "{}: {}",
            t(locale.get(), Key::GameDetailBoard),
            board.display_label()
        )
    };
    view! {
        <span class="search-badge search-badge-board" title=title>{board.display_label()}</span>
    }
}
