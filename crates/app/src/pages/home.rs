use crate::server_fns::SystemSummary;
use crate::ui::modern::home::SystemDirectory;
use leptos::prelude::*;
use leptos_router::components::A;
use replay_control_core::insiders::Interface;
use replay_control_core::systems::system_abbreviation;
use server_fn::ServerFnError;

use crate::client_cache::{RecsCache, use_frozen_resource};
use crate::components::confirm_dialog::use_confirm_dialog;
use crate::components::game_section_row::GameSectionRow;
use crate::components::game_shelf::GameShelf;
use crate::components::hero_card::{FeaturedControls, FeaturedGame, GameScrollCard};
use crate::components::saved_searches::SavedLinks;
use crate::components::setup_checklist::SetupChecklist;
use crate::components::stat_card::StatCard;
use crate::components::system_card::SystemCard;
use crate::hooks::use_scroll_memory;
use crate::i18n::{Key, key_from_str, t, tf, use_i18n};
use crate::server_fns;
use crate::server_fns::RecentWithArt;
use crate::ui::HomeShortcuts;
use crate::util::format_storage_size_short;

#[component]
pub fn HomePage() -> impl IntoView {
    let i18n = use_i18n();
    let modern = expect_context::<Interface>() == Interface::Modern;
    let controls = FeaturedControls::from_context();
    let confirm_dialog = use_confirm_dialog();
    let info = Resource::new_blocking(|| (), |_| server_fns::get_info());
    let recents = Resource::new(|| (), |_| server_fns::get_recents());
    let removed = RwSignal::new(Vec::<String>::new());
    let visible =
        move |entry: &&RecentWithArt| !removed.read().contains(&entry.entry.marker_filename);
    let systems = Resource::new_blocking(|| (), |_| server_fns::get_systems());
    // Freeze the recommendations snapshot client-side so browser Back resumes the
    // same set (see `client_cache` for the deliberate no-invalidation tradeoff:
    // stale-until-reload after a favorite/storage mutation).
    let recommendations = use_frozen_resource(expect_context::<RecsCache>().0, || {
        server_fns::get_recommendations()
    });

    let on_delete = Callback::new(move |marker_filename: String| {
        let locale = i18n.locale.get_untracked();
        confirm_dialog.confirm(
            t(locale, Key::HomeDeleteRecent),
            t(locale, Key::HomeDeleteRecentConfirm),
            t(locale, Key::HomeDeleteRecent),
            true,
            Callback::new(move |()| {
                let marker_filename = marker_filename.clone();
                // Defer the optimistic removal into the async task: removing the
                // recent unmounts its card, which would drop this very Callback
                // mid-run (wasm "closure invoked recursively or after being
                // dropped"). Running it after this returns avoids that.
                leptos::task::spawn_local(async move {
                    removed.update(|markers| markers.push(marker_filename.clone()));
                    if server_fns::delete_recent(crate::page_library_key(), marker_filename.clone())
                        .await
                        .is_err()
                    {
                        removed
                            .try_update(|markers| markers.retain(|name| name != &marker_filename));
                    }
                });
            }),
        );
    });

    view! {
        <div class="page home-page">
            <SetupChecklist />
            <HomeShortcuts />
            <div class="home-feed">
                <section class="section home-search-section">
                    <A href="/search" attr:class="search-page-input home-search-link">
                        <span class="home-search-placeholder">
                            {move || t(i18n.locale.get(), Key::SearchPlaceholder)}
                        </span>
                    </A>
                </section>

                <section class="section">
                    <h2 class="section-title">{move || t(i18n.locale.get(), Key::HomeLastPlayed)}</h2>
                    <Suspense fallback=move || view! { <HeroCardSkeleton /> }>
                        {move || Suspend::new(async move {
                            let locale = i18n.locale.get();
                            let entries = recents.await?;
                            Ok::<_, ServerFnError>(move || {
                                if let Some(last) = entries.iter().find(visible).cloned() {
                                    let marker = last.entry.marker_filename;
                                    view! {
                                        <div class="recent-card-wrapper">
                                            <FeaturedGame game=last.entry.game controls box_art_url=last.box_art_url />
                                            <button
                                                class="recent-delete-btn"
                                                title=t(locale, Key::HomeDeleteRecent)
                                                on:click=move |_| on_delete.run(marker.clone())
                                            >
                                                "×"
                                            </button>
                                        </div>
                                    }.into_any()
                                } else {
                                    view! { <p class="empty-state">{t(locale, Key::HomeNoGamesPlayed)}</p> }.into_any()
                                }
                            })
                        })}
                    </Suspense>
                </section>

                <section class="section">
                    <h2 class="section-title">{move || t(i18n.locale.get(), Key::HomeRecentlyPlayed)}</h2>
                    <Suspense fallback=move || view! { <RecentlyPlayedSkeleton /> }>
                        {move || Suspend::new(async move {
                            let locale = i18n.locale.get();
                            let entries = recents.await?;
                            Ok::<_, ServerFnError>(move || {
                                let items: Vec<_> = entries.iter().filter(visible).skip(1).take(crate::MAX_PICKS).cloned().collect();
                                if items.is_empty() {
                                    view! { <p class="empty-state">{t(locale, Key::HomeNoRecent)}</p> }.into_any()
                                } else {
                                    view! { <RecentsScrollRow items on_delete /> }.into_any()
                                }
                            })
                        })}
                    </Suspense>
                </section>

                <SavedLinks />
                <div id="home-discover" class="home-discover">
                    <Suspense fallback=move || view! { <RecommendationsSkeleton /> }>
                        {move || Suspend::new(async move {
                            let locale = i18n.locale.get();
                            let data = recommendations.await?;
                            Ok::<_, ServerFnError>(view! { <RecommendationSections data locale /> })
                        })}
                    </Suspense>
                </div>
            </div>
            <div class="home-library" id="home-library">
                <section class="section">
                    <h2 class="section-title">{move || t(i18n.locale.get(), Key::HomeLibrary)}</h2>
                    <Suspense fallback=move || view! { <div class="loading">{move || t(i18n.locale.get(), Key::CommonLoading)}</div> }>
                        {move || Suspend::new(async move {
                            let locale = i18n.locale.get();
                            let info = info.await?;
                            let storage_pct = if info.disk_total_bytes > 0 {
                                ((info.disk_used_bytes as f64 / info.disk_total_bytes as f64) * 100.0).round() as u8
                            } else {
                                0
                            };
                            let storage_label = {
                                let kind = info.storage_kind.to_uppercase();
                                let (used_num, used_unit) = format_storage_size_short(info.disk_used_bytes);
                                let (total_num, total_unit) = format_storage_size_short(info.disk_total_bytes);
                                if used_unit == total_unit {
                                    format!("{used_num} / {total_num} {total_unit} {kind}")
                                } else {
                                    format!("{used_num} {used_unit} / {total_num} {total_unit} {kind}")
                                }
                            };
                            Ok::<_, ServerFnError>(view! {
                                <div class="stats-grid">
                                    <StatCard value=info.total_games.to_string() label=t(locale, Key::StatsGames) />
                                    <StatCard value=info.systems_with_games.to_string() label=t(locale, Key::CommonSystems) />
                                    <StatCard value=info.total_favorites.to_string() label=t(locale, Key::StatsFavorites) />
                                    <StorageBarCard pct=storage_pct detail=storage_label />
                                </div>
                            })
                        })}
                    </Suspense>
                </section>

                <section class="section">
                    {(!modern).then(|| view! {
                        <h2 class="section-title">{move || t(i18n.locale.get(), Key::CommonSystems)}</h2>
                    })}
                    <Suspense fallback=move || view! { <div class="loading">{move || t(i18n.locale.get(), Key::CommonLoading)}</div> }>
                        {move || Suspend::new(async move {
                            let systems = systems.await?;
                            Ok::<_, ServerFnError>(if modern {
                                view! { <SystemDirectory systems /> }.into_any()
                            } else {
                                view! { <SystemGrid systems /> }.into_any()
                            })
                        })}
                    </Suspense>
                </section>
            </div>
        </div>
    }
}

/// The "Recently Played" horizontal row. Extracted so it can keep its
/// horizontal scroll across browser Back via `use_scroll_memory`. The signature
/// is the recents markers, so playing/removing a game (which changes the row)
/// starts it back at 0 instead of restoring a stale offset.
#[component]
fn RecentsScrollRow(
    items: Vec<RecentWithArt>,
    #[prop(into)] on_delete: Callback<String>,
) -> impl IntoView {
    let i18n = use_i18n();
    let row_ref = NodeRef::<leptos::html::Div>::new();
    use_scroll_memory(row_ref, || {
        let path = leptos_router::hooks::use_location()
            .pathname
            .get_untracked();
        let key = format!("{path}|recently-played");
        let sig = items
            .iter()
            .map(|item| item.entry.marker_filename.as_str())
            .collect::<Vec<_>>()
            .join("|");
        (key, sig)
    });

    view! {
        <GameShelf row=row_ref>
            {items.into_iter().map(|item| {
                let name = item.entry.game.display_name.clone().unwrap_or_else(|| item.entry.game.rom_filename.clone());
                let href = format!("/games/{}/{}", item.entry.game.system, urlencoding::encode(&item.entry.game.rom_filename));
                let art_url = item.box_art_url.clone();
                let system = system_abbreviation(&item.entry.game.system);
                let system_folder = item.entry.game.system.clone();
                let marker = item.entry.marker_filename.clone();
                view! {
                    <div class="recent-card-wrapper">
                        <GameScrollCard href name system system_folder box_art_url=art_url />
                        <button
                            class="recent-delete-btn"
                            title=move || t(i18n.locale.get(), Key::HomeDeleteRecent)
                            on:click=move |_| on_delete.run(marker.clone())
                        >
                            "×"
                        </button>
                    </div>
                }
            }).collect::<Vec<_>>()}
        </GameShelf>
    }
}

#[component]
fn StorageBarCard(pct: u8, detail: String) -> impl IntoView {
    let width = format!("width:{}%", pct);
    view! {
        <div class="stat-card">
            <div class="storage-bar">
                <div class="storage-bar-fill" style=width></div>
            </div>
            <div class="stat-value">{format!("{}%", pct)}</div>
            <div class="stat-label">{detail}</div>
        </div>
    }
}

/// Skeleton placeholder for the hero card while recents stream in.
#[component]
fn HeroCardSkeleton() -> impl IntoView {
    view! {
        <div class="skeleton-hero skeleton-shimmer">
            <div class="skeleton-hero-thumb"></div>
            <div class="skeleton-hero-info">
                <div class="skeleton-hero-title"></div>
                <div class="skeleton-hero-system"></div>
            </div>
        </div>
    }
}

/// Skeleton placeholder for the recently played scroll row while recents stream in.
#[component]
fn RecentlyPlayedSkeleton() -> impl IntoView {
    view! {
        <div class="scroll-card-row">
            {(0..6).map(|_| view! {
                <div class="skeleton-card skeleton-shimmer">
                    <div class="skeleton-card-image"></div>
                    <div class="skeleton-card-text"></div>
                    <div class="skeleton-card-subtext"></div>
                </div>
            }).collect::<Vec<_>>()}
        </div>
    }
}

/// Skeleton placeholder shown while recommendations are loading (streaming SSR).
/// Mimics 2 recommendation sections with shimmer-animated cards.
#[component]
fn RecommendationsSkeleton() -> impl IntoView {
    let section = |_| {
        view! {
            <section class="section">
                <div class="skeleton-title skeleton-shimmer"></div>
                <div class="scroll-card-row">
                    {(0..6).map(|_| view! {
                        <div class="skeleton-card skeleton-shimmer">
                            <div class="skeleton-card-image"></div>
                            <div class="skeleton-card-text"></div>
                            <div class="skeleton-card-subtext"></div>
                        </div>
                    }).collect::<Vec<_>>()}
                </div>
            </section>
        }
    };
    view! {
        {section(0)}
        {section(1)}
    }
}

#[component]
fn RecommendationSections(
    data: server_fns::RecommendationData,
    locale: crate::i18n::Locale,
) -> impl IntoView {
    let has_discover = !data.discover_pills.is_empty();
    let random_picks = if data.random_picks.games.is_empty() {
        None
    } else {
        Some(data.random_picks)
    };

    view! {
        {random_picks.map(|rp| {
            view! { <GameSectionRow section=rp /> }
        })}

        {data.favorites_picks.map(|fp| {
            view! { <GameSectionRow section=fp /> }
        })}

        {data.curated_spotlight.map(|spotlight| {
            view! { <GameSectionRow section=spotlight /> }
        })}

        <Show when=move || has_discover>
            <section class="section">
                <h2 class="section-title">{t(locale, Key::HomeDiscover)}</h2>
                <div class="discover-links">
                    {data.discover_pills.iter().map(|pill| {
                        let href = pill.href.clone();
                        let label_key = pill.label_key.clone();
                        let label_args = pill.label_args.clone();
                        let label = if let Some(key) = key_from_str(&label_key) {
                            let args: Vec<&str> = label_args.iter().map(|s| s.as_str()).collect();
                            tf(locale, key, &args)
                        } else {
                            label_key.clone()
                        };
                        view! { <A href=href attr:class="discover-link">{label}</A> }
                    }).collect::<Vec<_>>()}
                </div>
            </section>
        </Show>
    }
}

/// An inert, greyed-out system card for systems with no games.
/// Not clickable — just a plain div with the `.empty` class.
#[component]
pub(crate) fn SystemGrid(systems: Vec<SystemSummary>) -> impl IntoView {
    let cards = systems
        .into_iter()
        .map(|system| {
            if system.game_count > 0 {
                let href = format!("/games/{}", system.folder_name);
                view! { <SystemCard system href /> }.into_any()
            } else {
                view! { <EmptySystemCard system /> }.into_any()
            }
        })
        .collect_view();
    view! { <div class="systems-grid">{cards}</div> }
}

#[component]
fn EmptySystemCard(system: SystemSummary) -> impl IntoView {
    let i18n = use_i18n();
    let icon_src = format!("/static/icons/systems/{}.png", system.folder_name);

    view! {
        <div class="system-card empty">
            <div class="system-card-name">{system.display_name.clone()}</div>
            <div class="system-card-body">
                <img
                    class="system-card-icon"
                    src=icon_src
                    alt=""
                    onerror="this.style.display='none'"
                    loading="lazy"
                />
                <div class="system-card-text">
                    <div class="system-card-manufacturer">{system.manufacturer.clone()}</div>
                    <div class="system-card-count">
                        {move || t(i18n.locale.get(), Key::GamesNoGames).to_string()}
                    </div>
                </div>
            </div>
        </div>
    }
}
