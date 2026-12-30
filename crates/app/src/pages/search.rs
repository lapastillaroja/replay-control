use crate::ui::modern::collection::CollectionHeader;
use leptos::prelude::*;
use leptos_router::components::{A, Redirect};
#[cfg(feature = "hydrate")]
use leptos_router::hooks::use_navigate;
use leptos_router::hooks::{use_location, use_params_map, use_query_map};
use replay_control_core::search_scoring::SearchText;
use replay_control_core::systems::system_display_name;
use replay_control_core::{collection::Collection, insiders::Interface, systems::is_arcade_system};
use server_fn::ServerFnError;

use crate::components::filter_chips::FilterState;
use crate::components::game_list_item::{FavoriteChanges, GameListItem};
use crate::components::genre_dropdown::GenreDropdown;
use crate::components::search_controls::{
    FilterToggle, RandomGameButton, SearchControls, SearchScope,
};
use crate::components::search_params::{Scope, SearchParams};
use crate::hooks::use_debounced;
use crate::hooks::use_infinite_scroll;
use crate::i18n::{Key, Locale, t, tf, use_i18n};
use crate::server_fns::{self, GlobalSearchResults, RomListEntry};
use crate::ui::modern::playlists::{PlaylistShortcuts, SaveSearch};

#[component]
pub fn SearchRedirect(key: &'static str, filter: &'static str) -> impl IntoView {
    let mut query = use_query_map().get_untracked();
    let value = use_params_map()
        .read_untracked()
        .get(key)
        .unwrap_or_default();
    query.replace(filter, urlencoding::encode(&value).into_owned());
    view! { <Redirect path=format!("/search{}",query.to_query_string()) /> }
}

async fn search(
    p: SearchParams,
    offset: usize,
    modern: bool,
) -> Result<GlobalSearchResults, ServerFnError> {
    if !p.searchable() {
        return Ok(GlobalSearchResults::default());
    }
    server_fns::global_search(
        p.query,
        p.hide_hacks,
        p.hide_translations,
        p.hide_betas,
        p.hide_clones,
        p.multiplayer_only,
        p.coop_only,
        p.has_achievements,
        p.min_rating,
        p.genre,
        3,
        p.min_year,
        p.max_year,
        p.scope.systems.join(","),
        p.scope.developer,
        p.scope.board,
        offset,
        p.only_mature,
        modern,
    )
    .await
}

#[cfg(feature = "hydrate")]
const RECENT_SEARCHES_KEY: &str = "replay_recent_searches";
#[cfg(feature = "hydrate")]
const MAX_RECENT_SEARCHES: usize = 8;

#[component]
pub fn SearchPage() -> impl IntoView {
    let location = use_location();
    let modern = expect_context::<Interface>() == Interface::Modern;
    view! {
        <For each=move || [location.search.get()] key=String::clone let:_query>
            <SearchForm modern />
        </For>
    }
}

#[component]
fn SearchForm(modern: bool) -> impl IntoView {
    let i18n = use_i18n();
    if modern {
        provide_context(FavoriteChanges(RwSignal::new(0)));
    }
    let query_map = use_query_map();
    #[cfg(feature = "hydrate")]
    let navigate = StoredValue::new(use_navigate());

    // Read initial values from URL query params.
    let qm = query_map.read_untracked();
    let initial_query = qm.get("q").unwrap_or_default();
    let filters = FilterState::from_query_map(&qm);
    let scope = RwSignal::new(Scope::from_query(&qm));
    let autofocus = !modern || !scope.read_untracked().active();
    let editing = RwSignal::new(qm.get("edit").filter(|_| modern).unwrap_or_default());
    #[cfg(feature = "hydrate")]
    if modern {
        use crate::ui::modern::search::apply_defaults;
        apply_defaults(&qm, filters);
    }
    drop(qm);

    // Signals for user input.
    let search_input = RwSignal::new(initial_query);

    // Recent searches (client-side, loaded from localStorage).
    // Start empty on both SSR and hydrate so the DOM matches during hydration.
    // An Effect below populates the signal post-hydration from localStorage.
    let recent_searches: RwSignal<Vec<String>> = RwSignal::new(Vec::new());

    // Random game navigation state.
    let random_loading = RwSignal::new(false);

    // Genre list resource.
    let system = Memo::new(move |_| match scope.read().collection() {
        Some(Collection::System(id)) if modern => Some(id),
        _ => None,
    });
    let genres_resource = Resource::new_blocking(
        move || (system.get(), filters.only_mature.get()),
        |(system, mature)| async move {
            match system {
                Some(id) => server_fns::get_system_genres(id, mature).await,
                None => server_fns::get_all_genres().await,
            }
        },
    );

    // Load recent searches from localStorage after hydration.
    // This runs as a one-shot effect so SSR and hydration both see an empty
    // vec (no DOM mismatch), then the UI updates reactively once loaded.
    #[cfg(feature = "hydrate")]
    Effect::new(move || {
        recent_searches.set(load_recent_searches());
    });

    // Debounce the search input (400ms).
    let debounced_query = use_debounced(search_input, 400);

    let load = Callback::new(move |params: SearchParams| {
        params.apply(filters, scope, search_input, debounced_query);
    });
    let current = Memo::new(move |_| SearchParams::read(search_input.get(), filters, scope.get()));
    let submitted =
        Memo::new(move |_| SearchParams::read(debounced_query.get(), filters, scope.get()));
    #[cfg(feature = "hydrate")]
    {
        // The router finishes pushState after mount. Replacing it on the first
        // run would overwrite the previous history entry.
        Effect::watch(
            move || (submitted.get(), editing.get()),
            move |(params, id), _, _| {
                let mut url = params.exact_href();
                if !id.is_empty() {
                    url.push(if url.contains('?') { '&' } else { '?' });
                    url.push_str("edit=");
                    url.push_str(&urlencoding::encode(id));
                }
                let _ = window().history().and_then(|history| {
                    history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&url))
                });
            },
            false,
        );
        Effect::watch(
            move || debounced_query.get(),
            move |val, _, _| {
                if SearchText::classify(val) == SearchText::Ready {
                    save_recent_search(val);
                    recent_searches.set(load_recent_searches());
                }
            },
            false,
        );
    }

    let results = Resource::new(
        move || submitted.get(),
        move |params| search(params, 0, modern),
    );
    let match_query = move || {
        let query = debounced_query.read();
        (SearchText::classify(&query) == SearchText::Ready).then(|| query.clone())
    };
    let developer_results = Resource::new(match_query, |query| async move {
        match query {
            Some(q) => server_fns::search_by_developer(q, 3).await,
            None => Ok(None),
        }
    });
    let board_results = Resource::new(match_query, |query| async move {
        match query {
            Some(q) => server_fns::search_by_board(q, 3).await,
            None => Ok(None),
        }
    });
    let apply = Callback::new(move |filter: SearchMatch| {
        scope.update(|s| match filter {
            SearchMatch::Developer(name) => s.developer = name,
            SearchMatch::Board(tag) => s.board = tag,
        });
        search_input.set(String::new());
        debounced_query.set(String::new());
    });

    let no_matches = Signal::derive(move || {
        current.get() != submitted.get()
            || results.with(|value| {
                value
                    .as_ref()
                    .and_then(|v| v.as_ref().ok())
                    .is_none_or(|data| data.total_results == 0)
            })
    });
    let show_empty_panel = move || !current.read().has_criteria();
    let on_recent_click = move |query: String| {
        search_input.set(query.clone());
        debounced_query.set(query);
    };

    // Handler: remove a single recent search.
    let on_recent_remove = move |query: String| {
        #[cfg(feature = "hydrate")]
        {
            remove_recent_search(&query);
            recent_searches.set(load_recent_searches());
        }
        let _ = query;
    };

    // Handler: random game button.
    let on_random_game = move |_| {
        random_loading.set(true);
        #[cfg(feature = "hydrate")]
        {
            let navigate = navigate.get_value();
            let params = current.get_untracked();
            leptos::task::spawn_local(async move {
                let result = if modern && params.searchable() {
                    server_fns::random_search_match(params).await
                } else {
                    server_fns::random_game().await
                };
                match result {
                    Ok((system, rom_filename)) => {
                        let href =
                            format!("/games/{}/{}", system, urlencoding::encode(&rom_filename));
                        navigate(&href, Default::default());
                    }
                    Err(_) => {
                        random_loading.set(false);
                    }
                }
            });
        }
    };

    let expanded = RwSignal::new(false);
    let placeholder = Signal::derive(move || {
        let key = if modern && scope.read().active() {
            Key::GamesSearchPlaceholder
        } else {
            Key::SearchPlaceholder
        };
        t(i18n.locale.get(), key)
    });
    let genre_dropdown = view! {
        <Suspense>
            {move || Suspend::new(async move {
                let genre_list = genres_resource.await?;
                Ok::<_, ServerFnError>(if genre_list.is_empty() {
                    None
                } else {
                    Some(view! { <GenreDropdown genre=filters.genre genre_list /> })
                })
            })}
        </Suspense>
    }
    .into_any();

    view! {
        <div class="page search-page">
            <Show when=move||!editing.read().is_empty()>
                <A href=move||format!("/playlists/{}",urlencoding::encode(&editing.read())) attr:class="pl-back">
                    "‹ "{move||t(i18n.locale.get(),Key::PlBack)}
                </A>
            </Show>
            {modern.then(||view!{<CollectionHeader scope />})}
            <div class="global-search-controls" class:filters-expanded=move ||expanded.get()>
                {modern.then(move ||view!{<FilterToggle expanded/>})}
                <SearchControls
                    modern
                    query=search_input
                    filters
                    placeholder
                    show_clones=Signal::derive(move || filters.hide_clones.get() || system.read().as_deref().is_none_or(is_arcade_system))
                    autofocus
                    genre_dropdown=genre_dropdown
                />

                <SearchScope scope>
                    <Show when=move ||modern && !show_empty_panel()>
                        <Suspense><RandomGameButton matched=true disabled=no_matches loading=random_loading on_click=on_random_game /></Suspense>
                    </Show>
                </SearchScope>
                <Show when=move ||filters.only_mature.get()>
                    <button class="filter-chip filter-chip-active" on:click=move |_|filters.only_mature.set(false)>{move ||t(i18n.locale.get(),Key::GameDetailMatureCategory)}" ×"</button>
                </Show>
                <SaveSearch current editing load modern />
            </div>

            // Empty state panel: recent searches + random game.
            <Show when=move||show_empty_panel() && editing.read().is_empty()>
                <div class="search-empty-panel">
                    {modern.then(||view!{<PlaylistShortcuts />})}
                    <RecentSearches
                        searches=recent_searches
                        on_click=on_recent_click
                        on_remove=on_recent_remove
                    />
                    <RandomGameButton loading=random_loading on_click=on_random_game />
                </div>
            </Show>

            // Developer match block (horizontal scroll, shown above regular results).
            <Suspense fallback=|| ()>
                {move || Suspend::new(async move {
                    let locale = i18n.locale.get();
                    let query = debounced_query.get();
                    let dev = developer_results.await?;
                    Ok::<_, ServerFnError>(dev.map(|data| {
                        let more=data.other_developers.into_iter().map(|dev|(dev.name.clone(),dev.game_count,SearchMatch::Developer(dev.name))).collect::<Vec<_>>();
                        view! { <MatchPreview title=Key::SearchGamesBy others=Key::SearchOtherDevelopers
                            name=data.developer_name.clone() filter=SearchMatch::Developer(data.developer_name)
                            count=data.total_count games=data.games apply locale query
                            more /> }
                    }))
                })}
            </Suspense>

            // Arcade-board match block — same shape as the developer block.
            <Suspense fallback=|| ()>
                {move || Suspend::new(async move {
                    let locale = i18n.locale.get();
                    let query = debounced_query.get();
                    let board = board_results.await?;
                    Ok::<_, ServerFnError>(board.map(|data| {
                        let more=data.other_boards.into_iter().map(|board|(board.display_name,board.game_count,SearchMatch::Board(board.tag))).collect::<Vec<_>>();
                        view! { <MatchPreview title=Key::SearchGamesOn others=Key::SearchOtherBoards
                            name=data.board_display_name filter=SearchMatch::Board(data.board_tag)
                            count=data.total_count games=data.games apply locale query
                            more /> }
                    }))
                })}
            </Suspense>

            <Suspense fallback=move || view! {
                <div class="loading">{move || t(i18n.locale.get(), Key::CommonLoading)}</div>
            }>
                {move || Suspend::new(async move {
                    let locale = i18n.locale.get();
                    let data = results.await?;
                    let params = submitted.get_untracked();
                    let recognized=data.recognized.board.clone().map(|label|{
                        let rest=data.recognized.remaining_query.clone();
                        let remove=move |_|{
                            search_input.set(rest.clone());
                            debounced_query.set(rest.clone());
                        };
                        view!{<button class="filter-chip filter-chip-active recognized-board" on:click=remove>{label}" ×"</button>}
                    });
                    Ok::<_, ServerFnError>(view! {
                        {recognized}
                        <SearchResults data locale params scope modern />
                    })
                })}
            </Suspense>
        </div>
    }
}

/// Recent searches chip list.
#[component]
fn RecentSearches(
    searches: RwSignal<Vec<String>>,
    on_click: impl Fn(String) + Copy + Send + Sync + 'static,
    on_remove: impl Fn(String) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let i18n = use_i18n();

    let has_searches = move || !searches.read().is_empty();

    view! {
        <Show when=has_searches>
            <div class="recent-searches">
                <span class="recent-searches-label">
                    {move || t(i18n.locale.get(), Key::SearchRecentSearches)}
                </span>
                <div class="recent-searches-chips">
                    {move || {
                        searches.get().into_iter().map(|q| {
                            let q_click = q.clone();
                            let q_remove = q.clone();
                            let q_display = q.clone();
                            view! {
                                <span class="recent-chip">
                                    <button
                                        class="recent-chip-text"
                                        on:mousedown=move |ev| {
                                            ev.prevent_default();
                                            on_click(q_click.clone());
                                        }
                                    >
                                        {q_display}
                                    </button>
                                    <button
                                        class="recent-chip-remove"
                                        on:mousedown=move |ev| {
                                            ev.prevent_default();
                                            on_remove(q_remove.clone());
                                        }
                                    >
                                        {"\u{2715}"}
                                    </button>
                                </span>
                            }
                        }).collect::<Vec<_>>()
                    }}
                </div>
            </div>
        </Show>
    }
}

#[derive(Clone)]
enum SearchMatch {
    Developer(String),
    Board(String),
}

#[component]
fn MatchPreview(
    title: Key,
    others: Key,
    name: String,
    filter: SearchMatch,
    count: usize,
    games: Vec<RomListEntry>,
    apply: Callback<SearchMatch>,
    locale: Locale,
    query: String,
    more: Vec<(String, usize, SearchMatch)>,
) -> impl IntoView {
    let title = format!("{} {name} ({count})", t(locale, title));
    let hide_board = matches!(filter, SearchMatch::Board(_));
    let heading = format!("{} “{query}”", t(locale, others));
    let button = t(locale, Key::SearchAddFilter);
    let alternatives = (!more.is_empty()).then(|| {
        view! {
            <section class="developer-match-list">
                <h3 class="developer-match-heading">{heading}</h3>
                {more.into_iter().map(|(name,count,value)|view! {
                    <button class="developer-match-item" on:click=move |_| apply.run(value.clone())>
                        <span class="developer-match-name">{name}" ("{count}")"</span>
                        <span>{button}</span>
                    </button>
                }).collect_view()}
            </section>
        }
    });
    view! {
        <div class="search-group">
            <div class="search-group-header">
                <h3 class="search-group-title">{title}</h3>
                <button class="add-filter" on:click=move |_| apply.run(filter.clone())>{button}</button>
            </div>
            <div class="search-group-results">
                {games.into_iter().take(3).map(|result|view!{<SearchResultItem result show_system=true hide_board />}).collect_view()}
            </div>
        </div>
        {alternatives}
    }
}

#[component]
fn SearchResults(
    data: GlobalSearchResults,
    locale: Locale,
    params: SearchParams,
    scope: RwSignal<Scope>,
    modern: bool,
) -> impl IntoView {
    if SearchText::classify(&params.query) == SearchText::TooShort {
        return view! { <p class="empty-state" role="status">{t(locale, Key::SearchTooShort)}</p> }
            .into_any();
    }
    if !params.searchable() {
        return ().into_any();
    }
    if data.total_results == 0 {
        return view! { <p class="empty-state">{t(locale,Key::SearchNoResults)}</p> }.into_any();
    }
    if params.scope.active() {
        return view! { <ScopedGames data params locale modern /> }.into_any();
    }
    let summary = format!(
        "{} {} {} {}",
        data.total_results,
        t(locale, Key::SearchResultsSummary),
        data.total_systems,
        t(locale, Key::SearchSystems)
    );
    view! {
        <p class="search-summary">{summary}</p>
        <div class="search-groups">
            {data.groups.into_iter().map(|group| {
                let title=format!("{} ({})",group.system_display,group.total_matches);
                let filter=move |_| scope.update(|s|s.toggle_system(&group.system));
                view! {
                    <div class="search-group">
                        <div class="search-group-header">
                            <h3 class="search-group-title">{title}</h3>
                            <button class="add-filter" on:click=filter>{t(locale,Key::SearchAddFilter)}</button>
                        </div>
                        <div class="search-group-results">
                            {group.top_results.into_iter().map(|result|view! { <SearchResultItem result /> }).collect_view()}
                        </div>
                    </div>
                }
            }).collect_view()}
        </div>
    }.into_any()
}

#[component]
fn ScopedGames(
    data: GlobalSearchResults,
    params: SearchParams,
    locale: Locale,
    modern: bool,
) -> impl IntoView {
    let hide_board = !params.scope.board.is_empty() || data.recognized.board.is_some();
    let show_system = !modern || params.scope.systems.len() != 1;
    let total = data.total_results;
    let summary = tf(locale, Key::CountGames, &[&total.to_string()]);
    let rows = RwSignal::new(data.games);
    let sentinel = NodeRef::new();
    let finished = RwSignal::new(false);
    let more = Action::new(move |offset: &usize| {
        let next = search(params.clone(), *offset, modern);
        async move {
            let result = next.await?;
            if result.games.is_empty() {
                finished.try_set(true);
            } else {
                rows.try_update(|list| list.extend(result.games));
            }
            Ok::<_, ServerFnError>(())
        }
    });
    let load = move || {
        if !more.pending().get_untracked()
            && !finished.get_untracked()
            && rows.read_untracked().len() < total
        {
            more.dispatch(rows.read_untracked().len());
        }
    };
    use_infinite_scroll(sentinel, load);
    view! {
        <p class="search-summary">{summary}</p>
        <div class="search-group-results scoped-games">
            <For each=move ||rows.get() key=|row|row.rom_path.clone() let:result>
                <SearchResultItem result show_system hide_board />
            </For>
        </div>
        <Show when=move || !finished.get() && rows.read().len()<total>
            <div node_ref=sentinel>
                <button class="form-btn" disabled=move || more.pending().get() on:click=move |_|load()>{t(locale,Key::GamesLoadMore)}</button>
            </div>
        </Show>
    }
}

/// A single search result row — delegates to the shared `GameListItem`.
#[component]
fn SearchResultItem(
    result: RomListEntry,
    #[prop(optional)] show_system: bool,
    #[prop(optional)] hide_board: bool,
) -> impl IntoView {
    let genre = (!result.genre.is_empty()).then_some(result.genre);
    let system_display = show_system.then(|| system_display_name(&result.system));
    view! {
        <GameListItem system=result.system rom_filename=result.rom_filename
            display_name=result.display_name rom_path=result.rom_path box_art_url=result.box_art_url
            is_favorite=result.is_favorite genre rating=result.rating driver_status=result.driver_status board=result.board.filter(|_| !hide_board)
            show_system system_display />
    }
}

// ── localStorage helpers for recent searches ──────────────────────

#[cfg(feature = "hydrate")]
fn get_local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

#[cfg(feature = "hydrate")]
fn load_recent_searches() -> Vec<String> {
    let storage = match get_local_storage() {
        Some(s) => s,
        None => return Vec::new(),
    };
    let raw = match storage.get_item(RECENT_SEARCHES_KEY).ok().flatten() {
        Some(s) => s,
        None => return Vec::new(),
    };
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

#[cfg(feature = "hydrate")]
fn save_recent_search(query: &str) {
    let storage = match get_local_storage() {
        Some(s) => s,
        None => return,
    };
    let mut searches = load_recent_searches();
    // Remove duplicates.
    searches.retain(|s| s != query);
    // Prepend new search.
    searches.insert(0, query.to_string());
    // Trim to max.
    searches.truncate(MAX_RECENT_SEARCHES);
    if let Ok(json) = serde_json::to_string(&searches) {
        let _ = storage.set_item(RECENT_SEARCHES_KEY, &json);
    }
}

#[cfg(feature = "hydrate")]
fn remove_recent_search(query: &str) {
    let storage = match get_local_storage() {
        Some(s) => s,
        None => return,
    };
    let mut searches = load_recent_searches();
    searches.retain(|s| s != query);
    if let Ok(json) = serde_json::to_string(&searches) {
        let _ = storage.set_item(RECENT_SEARCHES_KEY, &json);
    }
}
