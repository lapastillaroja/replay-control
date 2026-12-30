use super::*;
use super::{artwork::ArtworkOptions, manager::EditLink};
use crate::components::{
    confirm_dialog::use_confirm_dialog,
    filter_chips::FilterState,
    genre_dropdown::GenreDropdown,
    search_controls::{FilterToggle, SearchControls, SearchScope},
    search_params::Scope,
};
use crate::server_fns::CoverChoice;
use crate::{
    components::game_list_item::{FavoriteChanges, GameListContent, GameListItem},
    hooks::use_debounced,
    server_fns::{PAGE_SIZE, PlaylistFilter, PlaylistRow, get_playlist},
};
use leptos_router::hooks::use_navigate;
use leptos_router::{
    components::Redirect,
    hooks::{use_params_map, use_query_map},
};
use replay_control_core::systems::system_display_name;

#[component]
pub fn PlaylistDetail() -> impl IntoView {
    let state = playlists();
    let params = use_params_map();
    let query = use_query_map();
    let route = move || {
        (
            params.read().get("id").unwrap_or_default(),
            query.read().get("edit").is_some(),
        )
    };
    view! {
        {(!state.modern).then(||view!{<Redirect path="/settings"/>})}
        <div class="page pl-page">
            <A href="/playlists" attr:class="pl-back">"‹ "{label(Key::MyPlaylists)}</A>
            <For each=move||[route()] key=Clone::clone let:route>
                <Detail id=route.0 editing=route.1/>
            </For>
        </div>
    }
}

#[derive(Clone, Copy)]
struct Controls {
    id: StoredValue<String>,
    editor: Editor,
    dragging: RwSignal<Option<GameKey>>,

    editing: bool,
    #[cfg(feature = "hydrate")]
    return_position: RwSignal<Option<usize>>,
}

#[component]
fn Detail(id: String, editing: bool) -> AnyView {
    let state = playlists();
    let id = StoredValue::new(id);
    let editor = Editor::new(|_| {});
    let return_position = RwSignal::new(None::<usize>);
    let controls = Controls {
        #[cfg(feature = "hydrate")]
        return_position,
        id,
        editor,
        dragging: RwSignal::new(None),
        editing,
    };
    let query = use_query_map().get_untracked();
    let text = RwSignal::new(query.get("q").unwrap_or_default());
    let debounced = use_debounced(text, 250);
    let filters = FilterState::from_query_map(&query);
    let scope = RwSignal::new(Scope::from_query(&query));
    let expanded = RwSignal::new(false);
    let sort = RwSignal::new(query.get("sort").unwrap_or_default());
    let filter = Memo::new(move |_| {
        if editing {
            PlaylistFilter {
                editing: true,
                ..Default::default()
            }
        } else {
            PlaylistFilter {
                search: SearchParams::read(debounced.get(), filters, scope.get()),
                editing: false,
                sort: sort.get(),
                offset: 0,
            }
        }
    });
    let page = RwSignal::new(0usize);
    #[cfg(feature = "hydrate")]
    Effect::new(move |_| {
        let Some(position) = window()
            .history()
            .ok()
            .and_then(|history| history.state().ok())
            .and_then(|value| value.as_string())
            .and_then(|value| value.strip_prefix("playlist-row:")?.parse::<usize>().ok())
        else {
            return;
        };
        return_position.set(Some(position));
        page.set(position.saturating_sub(1) / PAGE_SIZE);
    });
    let favorites = FavoriteChanges(RwSignal::new(0));
    provide_context(favorites);
    Effect::watch(
        move || filter.get(),
        move |_value, _, _| {
            page.set(0);
            return_position.set(None);
            #[cfg(feature = "hydrate")]
            {
                let query = _value.search.query_string();
                let mut url = format!("{}{query}", path(&id.get_value()));
                if !_value.sort.is_empty() {
                    url.push(if query.is_empty() { '?' } else { '&' });
                    url.push_str(&format!("sort={}", urlencoding::encode(&_value.sort)));
                }
                let _ = window().history().and_then(|h| {
                    h.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&url))
                });
            }
        },
        false,
    );
    let reset = move |_| {
        SearchParams::default().apply(filters, scope, text, debounced);
        sort.set(String::new());
    };
    let data = Resource::new(
        move || (state.revision.get(), favorites.0.get(), filter.get()),
        move |(_, _, filter)| get_playlist(id.get_value(), filter),
    );
    let results = move || {
        data.get().map(|result| result.map(|data| {
        let total = data.total;
        let manual = data.card.playlist.search.is_none();
        let systems = data.systems.len();
        let row_controls = Controls { editing: editing && manual, ..controls };
        view! {
            <PlaylistHeader controls card=data.card.clone() random=data.random nfs=data.nfs total systems/>
            {editing.then(||view!{<PlaylistEditor playlist=data.card.playlist editor choices=data.choices systems=data.systems/>})}
            {(total==0).then(||view!{<p>{label(Key::PlEmpty)}</p>})}
            <div class="pl-rows search-group-results">
                {render_rows(data.rows,0,row_controls,total)}
            <For each=move||1..=page.get().min(total.saturating_sub(1)/PAGE_SIZE) key=|p|*p let:index>
                <MoreRows filter=filter.get_untracked() index controls=row_controls total/>
            </For>
            </div>
            <Show when=move||(page.get()+1)*PAGE_SIZE < total>
                <button class="form-btn pl-more" on:click=move |_|page.update(|p|*p+=1)>{label(Key::PlMore)}</button>
            </Show>
        }
    }))
    };
    let systems = Signal::derive(move || {
        data.with(|result| {
            result
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .map(|p| p.systems.clone())
                .unwrap_or_default()
        })
    });
    let dropdown = move || {
        data.with(|result| {
            let page = result.as_ref()?.as_ref().ok()?;
            (!page.genres.is_empty()).then(
                || view! {<GenreDropdown genre=filters.genre genre_list=page.genres.clone()/>},
            )
        })
    };
    let sorting = move || {
        data.with(|result| {
            let page = result.as_ref()?.as_ref().ok()?;
            Some(view! {<SortOptions sort manual=page.card.playlist.search.is_none()/>})
        })
    };
    let placeholder = label(Key::PlFilter);
    view! {
        {(!editing).then(||view!{
            <div class="global-search-controls pl-filters" class:filters-expanded=move||expanded.get()>
                <FilterToggle expanded/>
                <SearchControls modern=true query=text filters placeholder=Signal::derive(move||placeholder().to_owned()) show_clones=true
                    genre_dropdown=view!{<Suspense>{dropdown}</Suspense>}.into_any()/>
                <SearchScope scope choices=systems>
                    <Suspense>{sorting}</Suspense>
                    <button class="filter-chip pl-clear" on:click=reset>{label(Key::SearchClear)}</button>
                </SearchScope>
            </div>
        })}
        {editor.message()}
        <ErrorBoundary fallback=move |_|view!{<p role="alert">{label(Key::PlMissing)}</p>}>
            <Transition fallback=move||view!{<p>{label(Key::CommonLoading)}</p>}>{results}</Transition>
        </ErrorBoundary>
    }.into_any()
}

#[component]
fn SortOptions(sort: RwSignal<String>, manual: bool) -> impl IntoView {
    let choices = [
        ("", Key::PlDefault),
        ("name", Key::HomeSortName),
        ("system", Key::GameDetailSystem),
        ("year", Key::FilterYears),
        ("added", Key::PlAdded),
    ];
    let options = choices
        .into_iter()
        .filter(|(v, _)| manual || *v != "added")
        .map(|(value, key)| {
            let selected = sort.get_untracked() == value;
            view! {<option value=value selected=selected>{label(key)}</option>}
        })
        .collect_view();
    view! {<select class="filter-genre-select" aria-label=label(Key::PlSort) bind:value=sort>{options}</select>}
}

#[component]
fn PlaylistHeader(
    controls: Controls,
    card: PlaylistCard,
    random: Option<GameKey>,
    nfs: bool,
    total: usize,
    systems: usize,
) -> AnyView {
    let locale = use_i18n().locale;
    let count = move || tf(locale.get(), Key::PlCount, &[&total.to_string()]);
    let category = kind(&card.playlist);
    let systems_label = label(if systems == 1 {
        Key::GameDetailSystem
    } else {
        Key::CommonSystems
    });
    let random =
        random.map(|g| format!("/games/{}/{}", g.system, urlencoding::encode(&g.filename)));
    let title = card.playlist.name.clone();
    let Controls { id, editing, .. } = controls;
    view! {
            <section class="pl-panel pl-header">
                <Art covers=card.covers artwork=card.playlist.artwork/>
                <div class="pl-summary">
                    <div class="pl-heading"><small>{label(category)}</small>
                    <h1 class="page-title">{title}</h1>
                    <small>{count}" · "{systems}" "{systems_label}</small></div>
                    <div class="pl-tools">
                        {if editing{
                            view!{<A href=path(&id.get_value()) attr:class="form-btn pl-link pl-primary">{label(Key::PlDone)}</A>}.into_any()
                        }else{
                            view!{
                                {if let Some(href)=random{
                                    view!{<A href=href attr:class="form-btn pl-link pl-primary">{label(Key::SearchRandomGame)}</A>}.into_any()
                                }else{view!{<button class="form-btn" disabled>{label(Key::SearchRandomGame)}</button>}.into_any()}}
                                <EditLink id=card.playlist.id/>
                            }.into_any()
                        }}
                    </div>

                    {nfs.then(||view!{<A href="/settings/metadata" attr:class="form-hint">{label(Key::PlScan)}</A>})}
                </div>
            </section>

    }.into_any()
}

#[component]
fn MoreRows(
    mut filter: PlaylistFilter,
    index: usize,
    controls: Controls,
    total: usize,
) -> impl IntoView {
    filter.offset = index * PAGE_SIZE;
    let data = LocalResource::new(move || get_playlist(controls.id.get_value(), filter.clone()));
    view! {<Suspense fallback=move||view!{<p>{label(Key::CommonLoading)}</p>}>
        {move||data.get().map(|result|result.map(|data|render_rows(data.rows,index*PAGE_SIZE,controls,total)))}
    </Suspense>}
}

fn render_rows(
    rows: Vec<PlaylistRow>,
    offset: usize,
    controls: Controls,
    total: usize,
) -> impl IntoView {
    #[cfg(feature = "hydrate")]
    {
        let last = offset + rows.len();
        Effect::new(move |_| {
            if let Some(position) = controls.return_position.get()
                && (offset + 1..=last).contains(&position)
                && let Some(row) = document().get_element_by_id(&format!("pl-row-{position}"))
            {
                controls.return_position.set(None);
                let options = web_sys::ScrollIntoViewOptions::new();
                options.set_block(web_sys::ScrollLogicalPosition::Center);
                row.scroll_into_view_with_scroll_into_view_options(&options);
            }
        });
    }
    rows.into_iter()
        .enumerate()
        .map(|(i, row)| {
            view! {
                <Row row controls position=offset+i+1 total/>
            }
        })
        .collect_view()
}

#[component]
fn Row(row: PlaylistRow, controls: Controls, position: usize, total: usize) -> AnyView {
    let game = StoredValue::new(row.key);
    let edit = move |change| controls.editor.run(&controls.id.get_value(), change);
    let actions = (controls.editing || row.game.is_none())
        .then(|| view! { <RowActions controls game position total/> }.into_any());

    let remember = move |_event: leptos::ev::MouseEvent| {
        #[cfg(feature = "hydrate")]
        if let Some(target) = _event.target().and_then(|target| {
            use wasm_bindgen::JsCast;
            target.dyn_into::<web_sys::Element>().ok()
        }) && target.closest("a").ok().flatten().is_some()
            && let Ok(history) = window().history()
        {
            let state = format!("playlist-row:{position}");
            let _ = history.replace_state(&state.into(), "");
        }
    };
    let drop = move |event: leptos::ev::DragEvent| {
        event.prevent_default();
        if controls.editing
            && let Some(source) = controls.dragging.get_untracked()
        {
            controls.dragging.set(None);
            edit(Edit::MoveGame(source, position))
        }
    };
    view! {
        <div class="pl-row" id=format!("pl-row-{position}") on:click=remember on:dragover=move|event|if controls.editing{event.prevent_default()} on:drop=drop>
            {if let Some(g) = row.game {
                let system_display = Some(system_display_name(&g.system));
                view! {
                    <GameListItem system=g.system rom_filename=g.rom_filename display_name=g.display_name
                        rom_path=g.rom_path box_art_url=g.box_art_url show_system=true system_display
                        show_favorite=!controls.editing is_favorite=g.is_favorite genre=Some(g.genre)
                        rating=g.rating board=g.board driver_status=g.driver_status actions/>
                }.into_any()
            } else {
                let system = game.get_value().system;
                let system_label = Some(system_display_name(&system));
                let status = view! { <span class="search-badge pl-status">{label(Key::PlUnavailable)}</span> };
                view! {
                    <div class="game-list-item pl-unavailable">
                        {(!controls.editing).then(|| view! {
                            <span class="rom-fav-btn" aria-hidden="true">"☆"</span>
                        })}
                        <GameListContent system display_name=row.name system_label status=Some(status.into_any())/>
                        {actions}
                    </div>
                }.into_any()
            }}
        </div>
    }.into_any()
}

#[component]
fn RowActions(
    controls: Controls,
    game: StoredValue<GameKey>,
    position: usize,
    total: usize,
) -> impl IntoView {
    let edit = move |change| controls.editor.run(&controls.id.get_value(), change);
    let reorder = move |to| edit(Edit::MoveGame(game.get_value(), to));
    let target = RwSignal::new(position.to_string());
    let changed = move || target.read().parse::<usize>().ok() != Some(position);
    let reset = move || target.set(position.to_string());
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let destination = target.get_untracked().parse::<usize>();
        if let Ok(to) = destination
            && to != position
            && (1..=total).contains(&to)
        {
            reorder(to);
        }
    };
    let arrow = move |to, key, icon| {
        view! {
            <button type="button" class="form-btn form-btn-secondary" disabled=to==position
                aria-label=label(key) title=label(key) on:click=move |_|reorder(to)>
                <ActionSvg icon/>
            </button>
        }
    };
    view! {
        <div class="pl-row-tools" class:pl-reorder=controls.editing>
            {controls.editing.then(|| view! {
                <span draggable="true" aria-hidden="true"
                    on:dragstart=move |_|controls.dragging.set(Some(game.get_value()))
                    on:dragend=move |_|controls.dragging.set(None)>"⠿"</span>
                <span class="pl-jump">{arrow(1, Key::PlTop, ActionIcon::Top)}</span>
                <form class="pl-position" on:submit=submit
                    on:keydown=move |event| if event.key()=="Escape" { reset() }>
                    <Show when=changed fallback=move ||arrow(position.saturating_sub(1).max(1), Key::PlUp, ActionIcon::Up)>
                        <button type="button" class="form-btn form-btn-secondary" title=label(Key::CommonCancel)
                            aria-label=label(Key::CommonCancel) on:click=move |_|reset()><ActionSvg icon=ActionIcon::Cancel/></button>
                    </Show>
                    <input type="number" class="form-input" min="1" max=total required inputmode="numeric"
                        aria-label=label(Key::PlPosition) title=label(Key::PlPosition) bind:value=target/>
                    <Show when=changed fallback=move ||arrow((position+1).min(total), Key::PlDown, ActionIcon::Down)>
                        <button type="submit" class="form-btn pl-primary" title=label(Key::PlPosition)
                            aria-label=label(Key::PlPosition)><ActionSvg icon=ActionIcon::Confirm/></button>
                    </Show>
                </form>
                <span class="pl-jump">{arrow(total, Key::PlBottom, ActionIcon::Bottom)}</span>
            })}
            <button type="button" title=label(Key::PlRemove) aria-label=label(Key::PlRemove)
                class="form-btn form-btn-danger pl-danger" on:click=move |_|edit(Edit::Remove(game.get_value()))>
                <ActionSvg icon=ActionIcon::Delete/>
            </button>
        </div>
    }
}

#[component]
fn PlaylistEditor(
    playlist: Playlist,
    editor: Editor,
    choices: Vec<CoverChoice>,
    systems: Vec<(String, usize)>,
) -> AnyView {
    let locale = use_i18n().locale;
    let dialog = use_confirm_dialog();
    let id = StoredValue::new(playlist.id);
    let name = RwSignal::new(playlist.name.clone());
    let original = StoredValue::new(playlist.name);
    let visible = playlist.visible;
    let edit = move |change| editor.run(&id.get_value(), change);
    let search = playlist
        .search
        .and_then(|s| serde_json::from_str::<SearchParams>(&s).ok())
        .map(|p| format!("{}&edit={}", p.exact_href(), id.get_value()));
    let navigate = StoredValue::new(use_navigate());
    let delete = Editor::new(move |_| navigate.get_value()("/playlists", Default::default()));
    let duplicate =
        Editor::new(move |new_id| navigate.get_value()(&path(&new_id), Default::default()));
    let remove = move |_| {
        let l = locale.get_untracked();
        dialog.confirm(
            t(l, Key::CommonDelete),
            t(l, Key::SearchDelete),
            t(l, Key::CommonDelete),
            true,
            Callback::new(move |_| delete.run(&id.get_value(), Edit::Delete)),
        );
    };
    view! {
        <section class="pl-panel pl-edit">
            <div class="pl-tools">
                <input class="form-input" maxlength="80" bind:value=name aria-label=label(Key::PlName)/>
                <button title=label(Key::CommonRename) aria-label=label(Key::CommonRename) class="form-btn form-btn-secondary" disabled=move||name.read().trim().is_empty()||name.read().trim()==original.get_value() on:click=move |_|edit(Edit::Rename(name.get_untracked()))>{action(ActionIcon::Edit,Key::CommonRename)}</button>
                {search.map(|href|view!{<A attr:title=label(Key::SearchEdit) attr:aria-label=label(Key::SearchEdit) href=href attr:class="form-btn form-btn-secondary pl-link">{action(ActionIcon::Search,Key::SearchEdit)}</A>})}
            </div>
            <div class="pl-tools">
                <label class="form-label"><input type="checkbox" checked=visible on:change=move |_|edit(Edit::Visible(!visible))/>" "{label(Key::PlVisible)}
                    <small class="form-hint">{label(Key::PlVisibilityHint)}</small>
                </label>
                <button title=label(Key::PlDuplicate) aria-label=label(Key::PlDuplicate) class="form-btn form-btn-secondary" on:click=move |_|duplicate.run(&id.get_value(),Edit::Duplicate)>{action(ActionIcon::Duplicate,Key::PlDuplicate)}</button>
                <button title=label(Key::CommonDelete) aria-label=label(Key::CommonDelete) class="form-btn form-btn-danger pl-danger" on:click=remove>{action(ActionIcon::Delete,Key::CommonDelete)}</button>
            </div>
            {delete.message()}{duplicate.message()}
        </section>
        <ArtworkOptions id editor choices systems current=playlist.artwork/>
    }.into_any()
}
