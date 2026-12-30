mod artwork;
mod detail;
mod manager;
mod picker;

pub use detail::PlaylistDetail;
pub use manager::PlaylistManager;
pub use picker::{Picker, PlaylistButton};

use crate::components::action_icon::{ActionIcon, ActionSvg};
use crate::{
    components::{game_shelf::GameShelf, search_params::SearchParams},
    i18n::{Key, t, tf, use_i18n},
    server_fns::{
        PlaylistCard, change_playlist, get_playlist_name, get_playlist_shortcuts, get_playlists,
    },
};
use leptos::prelude::*;
use leptos_router::components::A;
use replay_control_core::{
    insiders::{Access, Interface},
    playlist::{Artwork, Edit, FREE_LIMIT, GameKey, Playlist},
};

#[derive(Clone, Copy)]
struct Playlists {
    picker: RwSignal<Option<GameKey>>,
    revision: RwSignal<u64>,
    access: RwSignal<Access>,
    modern: bool,
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static CLIENT:std::cell::Cell<Option<Playlists>>=const{std::cell::Cell::new(None)};
}

pub fn provide_playlists() {
    let state = Playlists {
        picker: RwSignal::new(None),
        revision: RwSignal::new(0),
        access: expect_context(),
        modern: expect_context::<Interface>() == Interface::Modern,
    };
    provide_context(state);
    #[cfg(target_arch = "wasm32")]
    CLIENT.with(|c| c.set(Some(state)));
}

fn playlists() -> Playlists {
    #[cfg(target_arch = "wasm32")]
    return CLIENT
        .with(|c| c.get())
        .expect("playlists initialized at app root");
    #[cfg(not(target_arch = "wasm32"))]
    expect_context()
}

#[derive(Clone, Copy)]
struct Editor {
    save: Action<(String, Edit), Result<Option<String>, ServerFnError>>,
}

impl Editor {
    fn new(done: impl Fn(String) + Send + Sync + 'static) -> Self {
        let state = playlists();
        let save = Action::new(move |(id, edit): &(String, Edit)| {
            change_playlist(crate::page_library_key(), id.clone(), edit.clone())
        });
        Effect::watch(
            move || save.version().get(),
            move |_, _, _| {
                if let Some(Ok(Some(id))) = save.value().get_untracked() {
                    state.revision.update(|revision| *revision += 1);
                    done(id);
                }
            },
            false,
        );
        Self { save }
    }
    fn run(self, id: &str, edit: Edit) {
        if !self.save.pending().get_untracked() {
            self.save.dispatch((id.to_owned(), edit));
        }
    }
    fn message(self) -> impl IntoView {
        let locale = use_i18n().locale;
        move || match self.save.value().read().as_ref()? {
            Ok(Some(_)) => None,
            Ok(None) => {
                let message = tf(locale.get(), Key::PlLimit, &[&FREE_LIMIT.to_string()]);
                Some(
                    view! {
                        <p role="status" class="form-hint pl-limit">
                            {message}" "
                            <A href="/settings#settings-insiders">{label(Key::PlUnlimited)}</A>
                        </p>
                    }
                    .into_any(),
                )
            }
            Err(_) => Some(
                view! {
                    <p role="alert" class="error">{t(locale.get(), Key::PlaylistSaveError)}</p>
                }
                .into_any(),
            ),
        }
    }
}

fn label(key: Key) -> impl Fn() -> &'static str + Copy + Send + Sync {
    let locale = use_i18n().locale;
    move || t(locale.get(), key)
}

fn action(icon: ActionIcon, key: Key) -> AnyView {
    view! {<ActionSvg icon/><span class="action-label">{label(key)}</span>}.into_any()
}

fn kind(playlist: &Playlist) -> Key {
    if playlist.search.is_some() {
        Key::PlSmart
    } else {
        Key::PlManual
    }
}

fn path(id: &str) -> String {
    format!("/playlists/{id}")
}

#[component]
fn Art(covers: Vec<String>, #[prop(optional)] artwork: Artwork) -> impl IntoView {
    let n = covers.len();
    let layout = match artwork {
        Artwork::Featured(_) => "featured",
        Artwork::Panorama(_) => "panorama",
        Artwork::Systems | Artwork::Icon(_) => "icons",
        _ => "stack",
    };
    view! {
        <div class="pl-art" data-count=n data-layout=layout>
            {(n==0).then_some("♫")}
            {covers.into_iter().map(|src|view!{<img src=src loading="lazy" alt="" />}).collect_view()}
        </div>
    }
}

#[component]
fn PlaylistSection(children: Children) -> impl IntoView {
    view! {
        <section class="section pl-shelf">
            <div class="section-header">
                <h2 class="section-title">{label(Key::MyPlaylists)}</h2>
                <A href="/playlists" attr:class="section-link">{label(Key::PlManage)}" ›"</A>
            </div>
            {children()}
        </section>
    }
}

#[component]
pub fn PlaylistShortcuts() -> impl IntoView {
    let state = playlists();
    let links = Resource::new(move || state.revision.get(), |_| get_playlist_shortcuts());
    let content = move || {
        Suspend::new(async move {
            let items = links.await.ok()?;
            (!items.is_empty()).then(|| {
                view! {
                    <PlaylistSection>
                        <div class="pl-links discover-links">
                            {items.into_iter().map(|(id, name)| view! {
                                <A href=path(&id) attr:class="discover-link">{name}</A>
                            }).collect_view()}
                        </div>
                    </PlaylistSection>
                }
            })
        })
    };
    view! { <Suspense fallback=||()>{content}</Suspense> }
}

#[component]
pub fn PlaylistShelf() -> impl IntoView {
    let state = playlists();
    let data = Resource::new(move || state.revision.get(), |_| get_playlists(None, true));
    let content = move || {
        Suspend::new(async move {
            let cards = data.await.ok()?;
            (!cards.is_empty()).then(|| view! {
            <PlaylistSection>
                <GameShelf>
                    {cards.into_iter().map(|card| view! { <ShelfCard card/> }).collect_view()}
                </GameShelf>
            </PlaylistSection>
        })
        })
    };
    view! { <Suspense fallback=||()>{content}</Suspense> }
}

#[component]
fn ShelfCard(card: PlaylistCard) -> impl IntoView {
    let locale = use_i18n().locale;
    let count = card.count.to_string();
    let category = kind(&card.playlist);
    view! {
        <A href=path(&card.playlist.id) attr:class="pl-card">
            <Art covers=card.covers artwork=card.playlist.artwork/>
            <span class="scroll-card-name">{card.playlist.name}</span>
            <small>{label(category)}" · "{move||tf(locale.get(),Key::PlCount,&[&count])}</small>
        </A>
    }
}

#[component]
pub fn SaveSearch(
    current: Memo<SearchParams>,
    editing: RwSignal<String>,
    load: Callback<SearchParams>,
    modern: bool,
) -> impl IntoView {
    let locale = use_i18n().locale;
    let open = RwSignal::new(!editing.read_untracked().is_empty());
    let initial = Resource::new_blocking(
        move || editing.get(),
        |id| async move {
            if id.is_empty() {
                Ok(String::new())
            } else {
                get_playlist_name(id).await
            }
        },
    );
    let name = RwSignal::new(String::new());
    Effect::new(move |_| {
        if !editing.read().is_empty()
            && let Some(Ok(title)) = initial.get()
        {
            name.set(title);
        }
    });
    let initial_name = move || initial.get().and_then(Result::ok).unwrap_or_default();
    let loading_name =
        move || !editing.read().is_empty() && initial.with(|value| !matches!(value, Some(Ok(_))));
    let failed = move || initial.with(|result| matches!(result, Some(Err(_))));
    let saved = RwSignal::new(String::new());
    let editor = Editor::new(move |id| {
        saved.set(id);
        open.set(false);
        editing.set(String::new());
    });
    Effect::watch(
        move || current.get(),
        move |_, _, _| saved.set(String::new()),
        false,
    );
    let cancel = move || {
        open.set(false);
        editing.set(String::new());
    };
    let clear = move |_| {
        if editing.read_untracked().is_empty() {
            cancel();
        }
        load.run(SearchParams::default());
    };
    let start = move |_| {
        name.set(
            current
                .read_untracked()
                .suggestion(locale.get_untracked())
                .chars()
                .take(80)
                .collect(),
        );
        open.set(true);
    };
    let save = move |_| {
        let Ok(query) = serde_json::to_string(&*current.read_untracked()) else {
            return;
        };
        let name = name.get_untracked();
        let id = editing.read_untracked();
        let edit = if id.is_empty() {
            Edit::Create {
                name,
                search: Some(query),
                game: None,
            }
        } else {
            Edit::Search { name, query }
        };
        editor.run(&id, edit);
    };
    view! {
        <Show when=move||open.get()||*current.read()!=SearchParams::default()>
            <div class="search-tools">
                <button class="form-btn form-btn-secondary search-reset" on:click=clear>{label(Key::SearchClear)}</button>
                <Show when=move||modern&&(open.get()||current.read().searchable())>
                    <Show when=move||open.get() fallback=move||view!{
                        <Show when=move||saved.read().is_empty() fallback=move||view!{
                            <A href=move||path(&saved.read()) attr:class="form-btn save-search">{label(Key::SearchSaved)}" ›"</A>
                        }><button title=label(Key::SaveSearch) aria-label=label(Key::SaveSearch) class="form-btn save-search" on:click=start>{action(ActionIcon::Save,Key::SaveSearch)}</button></Show>
                    }>
                        <Suspense>
                        <input class="form-input search-name" maxlength="80" aria-label=label(Key::SearchName)
                            value=initial_name disabled=loading_name bind:value=name/>
                        <Show when=failed><p role="alert">{label(Key::PlMissing)}</p></Show>
                        <button title=label(Key::CommonSave) aria-label=label(Key::CommonSave) class="form-btn save-search" disabled=move||name.read().trim().is_empty()||!current.read().searchable()||editor.save.pending().get() on:click=save>{action(ActionIcon::Save,Key::CommonSave)}</button>
                        </Suspense>
                        <button class="form-btn form-btn-secondary" on:click=move |_|cancel()>{label(Key::CommonCancel)}</button>
                        <span class="form-hint">{label(Key::SmartPlaylistHint)}</span>
                        {editor.message()}
                    </Show>
                </Show>
            </div>
        </Show>
    }
}
